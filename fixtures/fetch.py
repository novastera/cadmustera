"""Downloads the reference corpus into fixtures/corpus/ (git-ignored, about 45 MB).

Real files with known difficulties, from two Apache-2.0 projects, pinned to a commit.
Standard library only.  Run from the repo root:
    python fixtures/fetch.py
"""
from pathlib import Path
from urllib.parse import quote
from urllib.request import urlopen

PDFJS = "https://raw.githubusercontent.com/mozilla/pdf.js/fee7cd0a70f98f3b3daed070ea6a3e16596b842d/test/pdfs/"
POI = "https://raw.githubusercontent.com/apache/poi/e922c8c0e7a3bdeec1344823a08af716d9ef9fce/test-data/"

FILES = {
    PDFJS: """
        tracemonkey.pdf freeculture.pdf 22060_A1_01_Plans.pdf issue3188.pdf
        arabic_rtl_logical_order.pdf ArabicCIDTrueType.pdf vertical.pdf perf_text_cjk_nonembedded.pdf
        rotation.pdf rotated.pdf empty.pdf empty_protected.pdf print_protection.pdf
        images_1bit_grayscale.pdf perf_images_scan_gray.pdf perf_images_smask.pdf perf_images_cmyk.pdf
        perf_images_jpeg_large.pdf perf_images_repeated.pdf perf_images_scan_bilevel.pdf
        perf_codecs_jpx.pdf perf_codecs_ccitt.pdf perf_codecs_jbig2.pdf
        poppler-395-0-fuzzed.pdf poppler-742-0-fuzzed.pdf poppler-937-0-fuzzed.pdf
        PDFBOX-3148-2-fuzzed.pdf GHOSTSCRIPT-698804-1-fuzzed.pdf
    """,
    POI: """
        document/saut_page.docx document/VariousPictures.docx document/footnotes.docx document/endnotes.docx
        document/deep-table-cell.docx document/rtl.docx document/headerFooter.docx document/comment.docx
        document/shapes-with-text.docx document/truncated62886.docx document/bug53475-password-is-pass.docx
        document/picture.doc document/table-merges.doc document/innertable.doc document/footnote.doc
        document/HeaderFooterUnicode.doc document/PasswordProtected.doc document/Fuzzed.doc
        spreadsheet/57893-many-merges.xlsx spreadsheet/deep-data.xlsx spreadsheet/picture.xlsx
        spreadsheet/58325_db.xlsx spreadsheet/WithChart.xlsx spreadsheet/unicodeSheetName.xlsx
        spreadsheet/poc-xmlbomb-empty.xlsx spreadsheet/xlsx-corrupted.xlsx
        spreadsheet/SimpleWithImages.xls spreadsheet/DBCSHeader.xls spreadsheet/password.xls
        spreadsheet/ex45698-22488.xls
        slideshow/with_japanese.pptx slideshow/table_test.pptx slideshow/bar-chart.pptx
        slideshow/45545_Comment.pptx slideshow/KEY02.pptx slideshow/smartart-rotated-text.pptx
        slideshow/54880_chinese.ppt slideshow/table_test.ppt slideshow/pictures.ppt
        slideshow/WithComments.ppt slideshow/Password_Protected-hello.ppt slideshow/iisd_report.ppt
    """,
}

if __name__ == "__main__":
    out = Path(__file__).parent / "corpus"
    out.mkdir(exist_ok=True)
    for base, names in FILES.items():
        for name in names.split():
            dest = out / name.rsplit("/", 1)[-1]
            if not dest.exists():
                with urlopen(base + quote(name)) as r:
                    dest.write_bytes(r.read())
    files = sorted(out.iterdir())
    print(len(files), "files,", sum(f.stat().st_size for f in files) // 1024, "KiB")
