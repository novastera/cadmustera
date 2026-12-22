"""Compares Cadmustera's text with independent readers, word by word.

    cargo build --release -p cadmustera --features cli
    python fixtures/fetch.py
    python fixtures/accuracy.py [file or directory ...]

recall    = share of the reference words that we also extracted (lost text lowers it)
precision = share of our words that the reference has (duplicated text lowers it)
order     = longest common word sequence / reference words (reading order; short files only)

References: pdftotext (poppler or xpdf) for PDF, python-docx, openpyxl and python-pptx for
OOXML. They are other opinions, not ground truth: look at a low score before trusting it.
DOC, XLS and PPT have no reference here and only show counts.
"""
import json
import os
import re
import subprocess
import sys
import tempfile
import unicodedata
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from difflib import SequenceMatcher
from pathlib import Path

ROOT = Path(__file__).parent
EXE = next((p for p in (ROOT.parent / "target/release").glob("cadmustera*") if p.suffix in ("", ".exe")), None)


def words(text):
    text = unicodedata.normalize("NFKC", text)
    # CJK has no spaces: compare it character by character.
    return re.findall(r"[\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]|[^\W_\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]+", text)


def ref_pdf(path):
    r = subprocess.run(["pdftotext", "-enc", "UTF-8", str(path), "-"], capture_output=True)
    if r.returncode:
        raise RuntimeError("pdftotext failed")
    return r.stdout.decode("utf8", "replace")


def ref_docx(path):
    from docx import Document
    from docx.oxml.ns import qn
    d, out = Document(str(path)), []
    parts = [d.element.body]
    for s in d.sections:
        parts += [p._element for p in (s.header, s.footer) if not p.is_linked_to_previous]
    for part in parts:
        for p in part.iter(qn("w:p")):
            out.append("".join(t.text or "" for t in p.iter(qn("w:t")) if next(t.iterancestors(qn("w:p"))) is p))
    return "\n".join(out)


def ref_xlsx(path):
    from openpyxl import load_workbook
    wb = load_workbook(path, read_only=True, data_only=True)
    # Numbers and dates are formatted differently by each reader: compare text cells only.
    return "\n".join(str(v) for ws in wb.worksheets if hasattr(ws, "iter_rows")
                     for row in ws.iter_rows(values_only=True) for v in row if isinstance(v, str))


def ref_pptx(path):
    from pptx import Presentation
    ns = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
    out = []
    for s in Presentation(str(path)).slides:
        for p in s.shapes._spTree.iter(ns + "p"):
            out.append("".join(t.text or "" for t in p.iter(ns + "t")))
        if s.has_notes_slide:
            out.append(s.notes_slide.notes_text_frame.text if s.notes_slide.notes_text_frame else "")
    return "\n".join(out)


REFERENCE = {".pdf": ref_pdf, ".docx": ref_docx, ".xlsx": ref_xlsx, ".pptx": ref_pptx}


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
            out += [c.get("text", "") for c in tables[e["kind"]["table_id"]]["cells"]]
        elif e["kind"]["type"] != "image_reference":
            out.append(e.get("text", ""))
    return "\n".join(out)


def report(f):
    try:
        doc = ours(f)
    except Exception as e:
        return f"{f.name:42}  {e}"
    got, scores = words(text_of(doc)), ""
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
    return f"{f.name:42}{scores:23}{len(got):8}{len(doc['tables']):7}{len(doc['assets']):7}  {codes or ''}"


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf8")
    if not EXE:
        sys.exit("build the CLI first: cargo build --release -p cadmustera --features cli")
    files = []
    for a in map(Path, sys.argv[1:] or [ROOT, ROOT / "corpus"]):
        files += sorted(a.iterdir()) if a.is_dir() else [a]
    files = [f for f in files if f.suffix in (".pdf", ".docx", ".xlsx", ".pptx", ".doc", ".xls", ".ppt")]
    print(f"{'file':42}{'recall':>8}{'precis.':>8}{'order':>7}{'words':>8}{'tables':>7}{'images':>7}  warnings")
    with ProcessPoolExecutor(max(1, (os.cpu_count() or 2) // 2)) as pool:
        for line in pool.map(report, files):
            print(line)
