"""Builds a second PDF benchmark, from documents whose exact text is known.

Downloads 47 pinned Markdown documents (MIT or Apache-2.0; English, Chinese, Japanese, Korean,
Arabic, Hebrew), prints them to PDF with Chrome or Edge, and with Word where it is installed, in
four page styles. The Markdown is the reference, so no PDF reader and no person had to judge it.
Do not tune the layout code on these files: they are here to tell whether it works on unseen ones.

    pip install markdown-it-py
    python fixtures/known_source.py <opendataloader-bench dir> <out dir>
    python fixtures/ground_truth.py <out dir>          # scores it, see there
"""
import html
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.request import urlopen

from markdown_it import MarkdownIt

RAW = "https://raw.githubusercontent.com/"
SOURCES = {
    "en rust-lang/reference/e88e83147c199adbf35ebf3619278fb20d310037/src/": """
        introduction abi conditional-compilation expressions notation keywords glossary
        type-coercions types/boolean visibility-and-privacy linkage""",
    "en apache/parquet-format/c71c5eff3c6c9a1ce9352b83693bc589cf299b74/": """
        README Compression Encodings BloomFilter Geospatial PageIndex""",
    "en opencontainers/runtime-spec/daf62c303ae60555e30974117c51e54a74cc54d7/": """
        runtime config-freebsd config-windows features style""",
    "en open-telemetry/semantic-conventions/444f2e492be10f9b52b483a0bf68582c55a0fa9d/docs/": """
        general/metrics general/events http/http-exceptions browser/browser-events
        cloud-providers/aws-sdk""",
    "zh KaiserY/trpl-zh-cn/b430f4c7040d15a8b22c6182253a02ed15faa16a/src/": """
        appendix-01-keywords appendix-02-operators ch00-00-introduction ch03-02-data-types
        ch09-03-to-panic-or-not-to-panic ch17-06-futures-tasks-threads""",
    "ja rust-lang-ja/book-ja/5092e5395bf32a65b277c3b1cc1a81ba288c7d46/src/": """
        appendix-01-keywords appendix-05-editions ch01-01-installation ch07-01-packages-and-crates
        ch15-00-smart-pointers ch16-00-concurrency""",
    "ko microsoft/generative-ai-for-beginners/899f0de456385848e639b37ec639ad6ea097f97a/translations/ko/": """
        00-course-setup/02-setup-local docs/SECURITY_GUIDELINES""",
    "ar microsoft/generative-ai-for-beginners/899f0de456385848e639b37ec639ad6ea097f97a/translations/ar/": """
        SECURITY 18-fine-tuning/RESOURCES 15-rag-and-vector-databases/data/perceptron""",
    "he microsoft/generative-ai-for-beginners/899f0de456385848e639b37ec639ad6ea097f97a/translations/he/": """
        SECURITY 18-fine-tuning/RESOURCES 15-rag-and-vector-databases/data/perceptron""",
}

BASE = "pre { white-space: pre-wrap } td, th { overflow-wrap: anywhere; text-align: start }"
GRID = "table { border-collapse: collapse } td, th { border: 1px solid #888; padding: 3px 6px }"
STYLES = {
    "book": GRID + "body { font: 11pt 'Times New Roman', serif }",
    "columns": """@page { margin: 15mm } body { columns: 2; font: 9pt Arial, sans-serif; text-align: justify }
        pre { font-size: 6.5pt } table { border-collapse: collapse; font-size: 7pt }
        th { border-bottom: 1px solid black } td, th { padding: 2px 5px }""",
    "report": GRID + """@page { margin: 22mm 18mm; @top-right { content: "Internal report 2026" }
        @bottom-center { content: "Page " counter(page) " of " counter(pages) } }
        body { font: 10.5pt Verdana, sans-serif } h1, h2 { color: #235 } pre { background: #eee; padding: 8px }
        tr:nth-child(even) { background: #f2f2f2 }""",
    "word": GRID + "body { font: 11pt Calibri, sans-serif } pre { font: 9pt Consolas }",
}
CJK = r"[\u3000-\u30ff\u3400-\u9fff\uff00-\uffef]"
BROWSERS = (
    r"C:\Program Files\Google\Chrome\Application\chrome.exe",
    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "google-chrome", "chromium",
)
WORD = """param($list) $word = New-Object -ComObject Word.Application; $word.DisplayAlerts = 0
try { foreach ($line in Get-Content -Encoding UTF8 $list) { $from, $to = $line.Split('|')
    $doc = $word.Documents.Open($from, $false, $true); $doc.ExportAsFixedFormat($to, 17); $doc.Close(0) }
} finally { $word.Quit() }"""


def visible(tokens):
    """Drops what a reader would not see, or would have to fetch: raw HTML and images."""
    for token in tokens:
        if token.type in ("html_block", "html_inline", "image"):
            continue
        if token.children is not None:
            token.children = list(visible(token.children))
        yield token


def inline(token):
    out = ""
    for child in token.children:
        if child.type in ("text", "code_inline"):
            out += child.content
        elif child.type in ("softbreak", "hardbreak"):
            out += "\n"
        elif child.type in ("strong_open", "strong_close"):
            out += "**"
    out = re.sub(rf"(?<={CJK})\n(?={CJK})", "", out.replace("****", ""))
    return re.sub(r"\s+", " ", out).strip()


def reference(tokens):
    """The document as plain Markdown: headings, paragraphs, lists, tables, and code."""
    blocks, lists, prefix, row = [], [], "", []
    for token in tokens:
        kind = token.type
        if kind == "heading_open":
            prefix = "#" * int(token.tag[1]) + " "
        elif kind in ("bullet_list_open", "ordered_list_open"):
            lists.append(int(token.attrGet("start") or 1) if kind.startswith("ordered") else None)
        elif kind in ("bullet_list_close", "ordered_list_close"):
            lists.pop()
        elif kind == "list_item_open":
            prefix = "  " * (len(lists) - 1) + ("- " if lists[-1] is None else f"{lists[-1]}. ")
            if lists[-1] is not None:
                lists[-1] += 1
        elif kind in ("fence", "code_block"):
            blocks.append(f"```\n{token.content.rstrip()}\n```")
        elif kind == "table_open":
            table = []
        elif kind == "tr_open":
            row = []
        elif kind == "tr_close":
            table.append("| " + " | ".join(row) + " |")
            if len(table) == 1:
                table.append("|" + " --- |" * len(row))
        elif kind == "table_close":
            blocks.append("\n".join(table))
        elif kind == "inline":
            text = inline(token)
            if token.level and in_cell:
                row.append(text.replace("|", "\\|"))
            elif text:
                blocks.append(prefix + (text.replace("**", "") if prefix.startswith("#") else text))
                prefix = ""
        in_cell = kind in ("td_open", "th_open")
    return "\n\n".join(blocks) + "\n"


def main(bench, out):
    out = Path(out).resolve()
    pdfs, truth = out / "pdfs", out / "ground-truth/markdown"
    pdfs.mkdir(parents=True, exist_ok=True)
    truth.mkdir(parents=True, exist_ok=True)
    shutil.copytree(Path(bench) / "src", out / "src", dirs_exist_ok=True)
    browser = next((b for b in map(shutil.which, BROWSERS) if b), None) or sys.exit("needs Chrome or Edge")
    has_word = sys.platform == "win32" and any(Path(r"C:\Program Files\Microsoft Office").glob("**/WINWORD.EXE"))
    files = [(base.split(), name) for base, names in SOURCES.items() for name in names.split()]

    def prepare(numbered):
        number, ((language, base), name) = numbered
        style = list(STYLES)[number % 4]
        if style == "word" and not has_word:
            return None
        with urlopen(f"{RAW}{base}{name}.md") as response:
            source = response.read().decode("utf8")
        parser = MarkdownIt("commonmark").enable("table")
        tokens = list(visible(parser.parse(source)))
        stem = f"{number:02}-{language}-{style}"
        (truth / f"{stem}.md").write_text(reference(tokens), "utf8", newline="\n")
        title = next((inline(t) for before, t in zip(tokens, tokens[1:]) if before.type == "heading_open"), stem)
        direction = "rtl" if language in ("ar", "he") else "ltr"
        page = temp / f"{stem}.html"
        page.write_text(
            f'<!DOCTYPE html><html lang="{language}" dir="{direction}"><meta charset="utf-8">'
            f"<title>{html.escape(title)}</title><style>{BASE}{STYLES[style]}</style>"
            f"<body>{parser.renderer.render(tokens, parser.options, {})}</body></html>", "utf8")
        if style != "word":
            subprocess.run([browser, "--headless", "--disable-gpu", f"--user-data-dir={temp / stem}",
                            "--no-pdf-header-footer", f"--print-to-pdf={pdfs / stem}.pdf", page.as_uri()],
                           check=True, capture_output=True, timeout=120)
            return None
        return f"{page}|{pdfs / stem}.pdf"

    with TemporaryDirectory(ignore_cleanup_errors=True) as temp:
        temp = Path(temp)
        with ThreadPoolExecutor(4) as pool:
            for_word = [job for job in pool.map(prepare, enumerate(files)) if job]
        if for_word:
            (temp / "list.txt").write_text("\n".join(for_word), "utf8")
            (temp / "word.ps1").write_text(WORD, "utf8")
            subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                            temp / "word.ps1", temp / "list.txt"], check=True, timeout=600)
    print(len(list(pdfs.glob("*.pdf"))), "of", len(files), "documents in", out)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(*sys.argv[1:])
