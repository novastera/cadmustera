"""Compares Cadmustera's text with independent readers, word by word.

    cargo build --release -p cadmustera --features cli
    python fixtures/fetch.py
    python fixtures/accuracy.py [file or directory ...]

recall    = share of the reference words that we also extracted (lost text lowers it)
precision = share of our words that the reference has (duplicated text lowers it)
order     = longest common word sequence / reference words (reading order; short files only)
notes     = footnote, endnote and comment elements we emitted

References: pdftotext (poppler or xpdf) for PDF; python-docx plus footnotes, endnotes
and comments for DOCX; openpyxl plus cell comments, threaded comments and chart
caches for XLSX; python-pptx plus slide comments and chart caches for PPTX;
Microsoft Word, or antiword if Word is absent, for DOC. Drawing text is read once:
Word also stores a VML fallback copy of each shape. They are other opinions, not
ground truth: look at a low score before trusting it. XLS and PPT have no reference
here and only show counts.
"""
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unicodedata
import zipfile
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from datetime import date, datetime
from difflib import SequenceMatcher
from pathlib import Path
from xml.etree import ElementTree as ET

ROOT = Path(__file__).parent
EXE = next((p for p in (ROOT.parent / "target/release").glob("cadmustera*") if p.suffix in ("", ".exe")), None)

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
A = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
P = "{http://schemas.openxmlformats.org/presentationml/2006/main}"
C = "{http://schemas.openxmlformats.org/drawingml/2006/chart}"
NOTE_MARK = re.compile(r"\[\^[^\]]+\]:?")
CELL_COMMENT = re.compile(r"\[Comment:\s*([^\]]*)\]")
SKIP_NOTE = {"separator", "continuationSeparator", "continuationNotice"}
MC_FALLBACK = "{http://schemas.openxmlformats.org/markup-compatibility/2006}Fallback"
ANTIWORD = shutil.which("antiword") or next(
    (p for p in (r"C:\Program Files\Git\mingw64\bin\antiword.exe",) if Path(p).exists()),
    None,
)


def words(text):
    text = unicodedata.normalize("NFKC", text)
    # CJK has no spaces: compare it character by character.
    return re.findall(r"[\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]|[^\W_\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]+", text)


def zip_xml(path, name):
    with zipfile.ZipFile(path) as z:
        if name not in z.namelist():
            return None
        return ET.fromstring(z.read(name))


def zip_names(path, prefix):
    with zipfile.ZipFile(path) as z:
        return [n for n in z.namelist() if n.startswith(prefix)]


def chart_text(value):
    try:
        return format(float(value), "g")
    except ValueError:
        return value


def chart_cache(path, numbers=True):
    """Series names, categories and cached values stored with Office charts."""
    out = []
    for name in zip_names(path, ""):
        if "/charts/chart" not in name or not name.endswith(".xml"):
            continue
        root = zip_xml(path, name)
        if root is None:
            continue
        for el in root.iter(C + "v"):
            if not el.text:
                continue
            text = chart_text(el.text)
            if numbers or not text.replace(".", "", 1).replace("-", "", 1).isdigit():
                out.append(text)
        for el in root.iter(A + "t"):
            if el.text:
                out.append(el.text)
    return out


def ref_pdf(path):
    r = subprocess.run(["pdftotext", "-enc", "UTF-8", str(path), "-"], capture_output=True)
    if r.returncode:
        raise RuntimeError("pdftotext failed")
    return r.stdout.decode("utf8", "replace")


def docx_notes(path):
    notes = []
    for part, tag in (("word/footnotes.xml", "footnote"), ("word/endnotes.xml", "endnote")):
        root = zip_xml(path, part)
        if root is None:
            continue
        for note in root:
            if note.get(f"{W}type") in SKIP_NOTE:
                continue
            text = "".join(t.text or "" for t in note.iter(f"{W}t")).strip()
            if text:
                notes.append(text)
    return notes


def ref_docx(path):
    from docx import Document
    from docx.oxml.ns import qn
    d, out = Document(str(path)), []

    def paragraphs(part):
        for p in part.iter(qn("w:p")):
            # Word stores drawing text twice: Choice plus a VML Fallback. Keep one.
            if any(a.tag == MC_FALLBACK for a in p.iterancestors()):
                continue
            out.append("".join(t.text or "" for t in p.iter(qn("w:t")) if next(t.iterancestors(qn("w:p"))) is p))

    for s in d.sections:
        if not s.header.is_linked_to_previous:
            paragraphs(s.header._element)
    paragraphs(d.element.body)
    out += docx_notes(path)
    for c in d.comments:
        if c.author:
            out.append(c.author)
        out.append(c.text)
    for s in d.sections:
        if not s.footer.is_linked_to_previous:
            paragraphs(s.footer._element)
    out += chart_cache(path)
    return "\n".join(out)


def cell_text(v):
    if v is None:
        return None
    if isinstance(v, str):
        return v
    if isinstance(v, datetime):
        return v.date().isoformat() if v.hour == v.minute == v.second == 0 else v.isoformat(sep=" ")
    if isinstance(v, date):
        return v.isoformat()
    if isinstance(v, bool):
        return "TRUE" if v else "FALSE"
    if isinstance(v, int):
        return str(v)
    if isinstance(v, float):
        return format(v, "g")
    return str(v)


def xlsx_threaded(path):
    """Threaded comments: who wrote each line, then the replies. The compatibility notice is not the text."""
    persons = {}
    for name in zip_names(path, "xl/persons/"):
        root = zip_xml(path, name)
        if root is None:
            continue
        for person in root:
            pid, display = person.get("id"), person.get("displayName")
            if pid and display:
                persons[pid] = display
    by_cell = {}
    for name in zip_names(path, "xl/threadedComments/"):
        root = zip_xml(path, name)
        if root is None:
            continue
        for comment in root:
            cell = (comment.get("ref") or "").upper()
            text = "".join(t.text or "" for t in comment.iter() if t.tag.endswith("}text") or t.tag == "text")
            if not cell or not text.strip():
                continue
            author = persons.get(comment.get("personId"), "")
            line = f"{author}: {text.strip()}" if author else text.strip()
            by_cell.setdefault(cell, []).append(line)
    return {cell: "\n".join(lines) for cell, lines in by_cell.items()}


def ref_xlsx(path):
    from openpyxl import load_workbook
    # read_only skips comments. Numbers are kept: they are document text.
    wb = load_workbook(path, data_only=True)
    threaded = xlsx_threaded(path)
    out = []
    for ws in wb.worksheets:
        for row in ws.iter_rows():
            for c in row:
                t = cell_text(c.value)
                if t:
                    out.append(t)
                thread = threaded.get(c.coordinate)
                if thread:
                    out.append(thread)
                elif c.comment and c.comment.text:
                    # Extraction keeps a legacy comment's text on the cell, not the author.
                    out.append(c.comment.text)
    # Chart numbers usually repeat the sheet; series names and titles do not.
    out += chart_cache(path, numbers=False)
    return "\n".join(out)


def pptx_comments(path):
    authors = {}
    root = zip_xml(path, "ppt/commentAuthors.xml")
    if root is not None:
        for a in root:
            authors[a.get("id")] = a.get("name") or ""
    out = []
    for name in zip_names(path, "ppt/comments/"):
        root = zip_xml(path, name)
        if root is None:
            continue
        for cm in root:
            author = authors.get(cm.get("authorId"))
            if author:
                out.append(author)
            for t in cm.iter(P + "text"):
                if t.text:
                    out.append(t.text)
    return out


def ref_pptx(path):
    from pptx import Presentation
    ns = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
    out = []
    for s in Presentation(str(path)).slides:
        for p in s.shapes._spTree.iter(ns + "p"):
            out.append("".join(t.text or "" for t in p.iter(ns + "t")))
        if s.has_notes_slide:
            out.append(s.notes_slide.notes_text_frame.text if s.notes_slide.notes_text_frame else "")
    out += pptx_comments(path)
    out += chart_cache(path, numbers=True)
    return "\n".join(out)


def _word_text(doc):
    parts = [doc.Content.Text]
    for i in range(1, doc.Sections.Count + 1):
        sec = doc.Sections.Item(i)
        for coll in (sec.Headers, sec.Footers):
            for j in range(1, coll.Count + 1):
                parts.append(coll.Item(j).Range.Text)
    for i in range(1, doc.Footnotes.Count + 1):
        parts.append(doc.Footnotes.Item(i).Range.Text)
    for i in range(1, doc.Endnotes.Count + 1):
        parts.append(doc.Endnotes.Item(i).Range.Text)
    for i in range(1, doc.Comments.Count + 1):
        c = doc.Comments.Item(i)
        parts.append(c.Author or "")
        parts.append(c.Range.Text)
    text = "\n".join(parts)
    return "".join(ch if ch.isprintable() or ch in "\n\t" else " " for ch in text)


def ref_doc_word(path):
    import win32com.client
    word = win32com.client.Dispatch("Word.Application")
    word.Visible = False
    word.DisplayAlerts = 0
    doc = word.Documents.Open(str(Path(path).resolve()), ReadOnly=True)
    try:
        return _word_text(doc)
    finally:
        doc.Close(False)
        word.Quit()


def ref_doc_antiword(path):
    if not ANTIWORD:
        raise RuntimeError("no DOC reader")
    r = subprocess.run([ANTIWORD, "-m", "UTF-8.txt", str(path)], capture_output=True)
    if r.returncode:
        r = subprocess.run([ANTIWORD, str(path)], capture_output=True)
    if r.returncode:
        raise RuntimeError("antiword failed")
    return r.stdout.decode("utf8", "replace")


def ref_doc(path):
    try:
        return ref_doc_word(path)
    except Exception:
        return ref_doc_antiword(path)


REFERENCE = {
    ".pdf": ref_pdf,
    ".docx": ref_docx,
    ".xlsx": ref_xlsx,
    ".pptx": ref_pptx,
    ".doc": ref_doc,
}


def ours(path):
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / "out.json"
        r = subprocess.run([EXE, "extract", str(path), "-o", str(out)], capture_output=True, text=True, encoding="utf8", timeout=300)
        if r.returncode:
            raise RuntimeError(r.stderr.strip()[:110])
        return json.loads(out.read_text("utf8"))


def text_of(doc):
    tables = {t["id"]: t for t in doc["tables"]}
    out = []
    for e in doc["elements"]:
        if e["kind"]["type"] == "table_reference":
            cells = [c.get("text", "") for c in tables[e["kind"]["table_id"]]["cells"]]
            out += [CELL_COMMENT.sub(r"\1", t) for t in cells]
        elif e["kind"]["type"] != "image_reference":
            out.append(NOTE_MARK.sub(" ", e.get("text", "")))
    return "\n".join(out)


def note_count(doc):
    return sum(1 for e in doc["elements"] if e["kind"]["type"] == "note")


def expected_notes(path):
    suf = path.suffix.lower()
    if suf == ".docx":
        from docx import Document
        return len(list(Document(str(path)).comments)) + len(docx_notes(path))
    if suf == ".pptx":
        return sum(1 for name in zip_names(path, "ppt/comments/") for _ in zip_xml(path, name) or [])
    return None


def report(f):
    try:
        doc = ours(f)
    except Exception as e:
        return f"{f.name:42}  {e}"
    got, scores = words(text_of(doc)), ""
    notes = note_count(doc)
    try:
        want = words(REFERENCE[f.suffix](f)) if f.suffix in REFERENCE else None
    except Exception as e:
        want, scores = None, f"  no reference ({type(e).__name__})"
    if want is not None:
        common = sum((Counter(got) & Counter(want)).values())
        order = ""
        if want and len(want) < 20_000:
            blocks = SequenceMatcher(None, want, got, autojunk=False).get_matching_blocks()
            order = f"{sum(b.size for b in blocks) / len(want):.2f}"
        scores = f"{common / len(want) if want else 1:8.2f}{common / len(got) if got else 1:8.2f}{order:>7}"
    codes = dict(Counter(w["code"] for w in doc.get("warnings", [])))
    extra = []
    try:
        want_notes = expected_notes(f)
    except Exception:
        want_notes = None
    if want_notes is not None and want_notes != notes:
        extra.append(f"notes {notes}/{want_notes}")
    warn = " ".join(x for x in (str(codes) if codes else "", " ".join(extra)) if x)
    return f"{f.name:42}{scores:23}{len(got):8}{len(doc['tables']):7}{len(doc['assets']):7}{notes:6}  {warn}"


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf8")
    if not EXE:
        sys.exit("build the CLI first: cargo build --release -p cadmustera --features cli")
    files = []
    for a in map(Path, sys.argv[1:] or [ROOT, ROOT / "corpus"]):
        files += sorted(a.iterdir()) if a.is_dir() else [a]
    files = [f for f in files if f.suffix in (".pdf", ".docx", ".xlsx", ".pptx", ".doc", ".xls", ".ppt")]
    print(f"{'file':42}{'recall':>8}{'precis.':>8}{'order':>7}{'words':>8}{'tables':>7}{'images':>7}{'notes':>6}  warnings")
    # Word COM is not reliable inside pool workers.
    serial = [f for f in files if f.suffix.lower() == ".doc"]
    parallel = [f for f in files if f.suffix.lower() != ".doc"]
    with ProcessPoolExecutor(max(1, (os.cpu_count() or 2) // 2)) as pool:
        lines = dict(zip(parallel, pool.map(report, parallel)))
    for f in serial:
        lines[f] = report(f)
    for f in files:
        print(lines[f])
