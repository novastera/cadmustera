"""Regenerates the small synthetic fixtures used by the integration tests.

Requires: python-docx, python-pptx, openpyxl, Pillow, reportlab.  From the repo root:
    python fixtures/generate.py
    python fixtures/generate.py big     # corpus/big.pdf: 2000 pages, not committed
"""
import io
import sys
import zipfile
from datetime import date
from pathlib import Path
from xml.etree import ElementTree as ET

from openpyxl import Workbook
from openpyxl.comments import Comment
from PIL import Image
from docx import Document
from docx.oxml import OxmlElement
from docx.enum.style import WD_STYLE_TYPE
from docx.oxml.ns import qn
from docx.shared import Inches
from pptx import Presentation
from reportlab.lib.pagesizes import A4
from reportlab.lib.utils import ImageReader
from reportlab.pdfgen import canvas

OUT = Path(__file__).parent


def png(color, size=(64, 48)):
    buf = io.BytesIO()
    Image.new("RGB", size, color).save(buf, "PNG")
    return buf.getvalue()


RED = png((220, 30, 30))
BLUE = png((30, 30, 220), (32, 32))


def docx():
    d = Document()
    d.core_properties.title = "Fixture Report"
    d.add_heading("Introduction", level=1)
    d.add_paragraph("Text before the red figure.")
    d.add_picture(io.BytesIO(RED), width=Inches(1))
    d.add_paragraph("Text after the red figure.")
    d.add_heading("Data", level=1)
    t = d.add_table(rows=2, cols=2)
    for r, row in enumerate([("Name", "Value"), ("alpha", "1")]):
        for c, v in enumerate(row):
            t.cell(r, c).text = v
    d.add_paragraph("The red figure again, then a blue one.")
    d.add_picture(io.BytesIO(RED), width=Inches(1))
    d.add_picture(io.BytesIO(BLUE), width=Inches(0.5))
    d.save(OUT / "images.docx")


def pdf():
    c = canvas.Canvas(str(OUT / "images.pdf"), pagesize=A4)
    c.setTitle("Fixture Report")
    w, h = A4
    c.setFont("Helvetica-Bold", 18)
    c.drawString(72, h - 72, "Introduction")
    c.setFont("Helvetica", 11)
    c.drawString(72, h - 100, "Text above the red figure.")
    c.drawImage(ImageReader(io.BytesIO(RED)), 72, h - 220, 96, 72)
    c.drawString(72, h - 240, "Caption: red figure.")
    c.drawString(72, 100, "Footer text far below the figure.")
    c.showPage()
    c.setFont("Helvetica", 11)
    c.drawString(72, h - 72, "Second page reuses the red figure.")
    c.drawImage(ImageReader(io.BytesIO(RED)), 72, h - 200, 96, 72)
    c.save()


LEFT = """The left column comes first and its text is con-
tinued on the next line without the hyphen. It
has a second sentence that fills the third line
and it ends here."""
RIGHT = """The right column is read after the left one,
although its lines are staggered against those
of the left column and would mix with them if
the page were read line by line."""


def lines(c, x, y, text, leading=12):
    for i, line in enumerate(text.splitlines()):
        c.drawString(x, y - i * leading, line)


def layout_pdf():
    """Running lines, two columns, list, code, ruled table, rotated text, a scan."""
    c = canvas.Canvas(str(OUT / "layout.pdf"), pagesize=A4)
    w, h = A4

    def page(n):
        c.setFont("Helvetica", 9)
        c.drawString(72, h - 40, "Annual Layout Report")
        c.drawRightString(w - 72, 30, f"Page {n}")

    page(1)
    c.setFont("Helvetica-Bold", 18)
    c.drawString(72, h - 100, "Two Columns")
    c.setFont("Helvetica", 10)
    lines(c, 72, h - 130, LEFT)
    lines(c, 320, h - 135, RIGHT)
    c.drawString(72, h - 220, "\u2022 first item")
    c.drawString(72, h - 234, "\u2022 second item")
    c.showPage()

    page(2)
    c.setFont("Helvetica", 10)
    c.drawString(72, h - 100, "A table with ruled lines:")
    for r, row in enumerate([("Name", "Unit", "Price"), ("Bolt", "box", "4.50"), ("Nut", "box", "3.20"), ("Washer", "bag", "1.10")]):
        for col, v in enumerate(row):
            c.drawString(80 + col * 100, h - 134 - r * 20, v)
    c.grid([72, 172, 272, 372], [h - 120 - r * 20 for r in range(5)])
    c.drawString(72, h - 230, "Some code:")
    c.setFont("Courier", 10)
    lines(c, 72, h - 250, "for item in list:\n    print(item)")
    c.saveState()
    c.translate(w - 40, h / 2)
    c.rotate(90)
    c.setFont("Helvetica", 10)
    c.drawString(0, 0, "Text along the margin")
    c.restoreState()
    c.showPage()

    c.drawImage(ImageReader(io.BytesIO(BLUE)), 0, 0, w, h)  # a page without text
    c.showPage()
    c.save()


def encrypted_pdf():
    c = canvas.Canvas(str(OUT / "encrypted.pdf"), encrypt="secret")
    c.drawString(72, 700, "Needs a password")
    c.save()


SCRIPTS = "\u4e2d\u6587 \u65e5\u672c\u8a9e\u30ab\u30ca \ud55c\uad6d\uc5b4 \u0627\u0644\u0639\u0631\u0628\u064a\u0629 \u0420\u0443\u0441\u0441\u043a\u0438\u0439 \u0395\u03bb\u03bb\u03b7\u03bd\u03b9\u03ba\u03ac \u0939\u093f\u0928\u094d\u0926\u0940 \u0e44\u0e17\u0e22"


def edge_docx():
    """Tracked changes, merged cells, an image in a cell, many scripts, code, header, a comment."""
    d = Document()
    d.sections[0].header.paragraphs[0].text = "Running header"
    p = d.add_paragraph("The price is ")
    for tag, text_tag, text in (("w:del", "w:delText", "10"), ("w:ins", "w:t", "12")):
        change = OxmlElement(tag)
        change.set(qn("w:id"), "1")
        change.set(qn("w:author"), "a")
        r, t = OxmlElement("w:r"), OxmlElement(text_tag)
        t.text = text
        r.append(t)
        change.append(r)
        p._p.append(change)
    p.add_run(" euros.")
    d.add_paragraph("one", style="List Number")
    d.add_paragraph("two", style="List Number")
    d.add_paragraph("\u05de\u05d7\u05d9\u05e8 12 USD")
    d.add_paragraph(SCRIPTS)
    d.styles.add_style("Source Code", WD_STYLE_TYPE.PARAGRAPH)  # as pandoc names it
    for line in ("if a < b:", "", "    swap(a, b)"):
        d.add_paragraph(line, style="Source Code")
    t = d.add_table(rows=3, cols=3)
    t.cell(0, 0).merge(t.cell(0, 1)).text = "wide"
    t.cell(1, 0).merge(t.cell(2, 0)).text = "tall"
    t.cell(0, 2).text = "a|b"
    t.cell(2, 2).text = "end"
    t.cell(1, 1).paragraphs[0].add_run().add_picture(io.BytesIO(RED), width=Inches(0.5))
    d.add_comment(runs=p.runs, text="Keep the new price.", author="A. Reader", initials="AR")
    d.save(OUT / "edge.docx")


W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
REL = "http://schemas.openxmlformats.org/package/2006/relationships"
REL_OFFICE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
CT = "http://schemas.openxmlformats.org/package/2006/content-types"


def notes_docx():
    """A comment, a footnote, an endnote, a header and a footer: each is its own element."""
    d = Document()
    d.sections[0].header.paragraphs[0].text = "Notes header"
    d.sections[0].footer.paragraphs[0].text = "Notes footer"
    p = d.add_paragraph("See the note")
    d.add_comment(runs=p.runs, text="Check this sentence.", author="A. Reader", initials="AR")
    path = OUT / "notes.docx"
    d.save(path)
    _add_docx_notes(path)


def _add_docx_notes(path):
    """python-docx 1.2 writes comments, not footnotes or endnotes: add those parts."""
    ET.register_namespace("w", W)
    ET.register_namespace("r", REL_OFFICE)
    with zipfile.ZipFile(path) as z:
        parts = {name: z.read(name) for name in z.namelist()}

    doc = ET.fromstring(parts["word/document.xml"])
    body = doc.find(f"{{{W}}}body")
    para = next(p for p in body.findall(f"{{{W}}}p") if p.find(f".//{{{W}}}t") is not None)
    for tag, nid in (("footnoteReference", "1"), ("endnoteReference", "2")):
        run = ET.SubElement(para, f"{{{W}}}r")
        ref = ET.SubElement(run, f"{{{W}}}{tag}")
        ref.set(f"{{{W}}}id", nid)
    parts["word/document.xml"] = ET.tostring(doc, xml_declaration=True, encoding="UTF-8")

    parts["word/footnotes.xml"] = _note_part("footnotes", "footnote", "1", "A footnote.")
    parts["word/endnotes.xml"] = _note_part("endnotes", "endnote", "2", "An endnote.")

    rels = ET.fromstring(parts["word/_rels/document.xml.rels"])
    ids = [rel.get("Id") for rel in rels]
    next_id = 1
    while f"rId{next_id}" in ids:
        next_id += 1
    for kind in ("footnotes", "endnotes"):
        rel = ET.SubElement(rels, f"{{{REL}}}Relationship")
        rel.set("Id", f"rId{next_id}")
        rel.set("Type", f"{REL_OFFICE}/{kind}")
        rel.set("Target", f"{kind}.xml")
        next_id += 1
    parts["word/_rels/document.xml.rels"] = ET.tostring(rels, xml_declaration=True, encoding="UTF-8")

    types = ET.fromstring(parts["[Content_Types].xml"])
    for kind, ctype in (
        ("footnotes", "application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"),
        ("endnotes", "application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml"),
    ):
        ov = ET.SubElement(types, f"{{{CT}}}Override")
        ov.set("PartName", f"/word/{kind}.xml")
        ov.set("ContentType", ctype)
    parts["[Content_Types].xml"] = ET.tostring(types, xml_declaration=True, encoding="UTF-8")

    with zipfile.ZipFile(path, "w") as z:
        for name, data in parts.items():
            z.writestr(name, data)


def _note_part(root, tag, nid, text):
    sep_id, cont_id = ("-1", "0") if tag == "footnote" else ("0", "1")
    return (
        f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<w:{root} xmlns:w="{W}">'
        f'<w:{tag} w:type="separator" w:id="{sep_id}"><w:p><w:r><w:separator/></w:r></w:p></w:{tag}>'
        f'<w:{tag} w:type="continuationSeparator" w:id="{cont_id}"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{tag}>'
        f'<w:{tag} w:id="{nid}"><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:{tag}>'
        f"</w:{root}>"
    ).encode()


def edge_xlsx():
    """Two sheets and a hidden one, a gap, a merged cell, text that looks like Markdown, a date, a comment."""
    wb = Workbook()
    ws = wb.active
    ws.title = "Prix \u20ac"
    ws.append(["Item", "Qty", "Note"])
    ws.append(["Bolt", 3, "a|b"])
    ws.append([])
    ws.append(["Total", 3.5, date(2024, 2, 29)])
    ws2 = wb.create_sheet("\u6570\u636e")
    ws2["B2"] = "merged"
    ws2.merge_cells("B2:C3")
    ws2["D3"] = "corner"
    ws2["D3"].comment = Comment("checked", "A. Reader")
    ws3 = wb.create_sheet("Old")
    ws3["A1"] = "draft"
    ws3.sheet_state = "hidden"
    wb.save(OUT / "edge.xlsx")


def edge_pptx():
    """Title, nested bullets, table, picture, speaker notes, an empty slide, an empty box."""
    prs = Presentation()
    s = prs.slides.add_slide(prs.slide_layouts[1])
    s.shapes.title.text = "Plan"
    tf = s.placeholders[1].text_frame
    tf.text = "outer"
    p = tf.add_paragraph()
    p.text, p.level = "inner", 1
    s.notes_slide.notes_text_frame.text = "Say hello first."
    s.shapes.add_picture(io.BytesIO(BLUE), 0, 0)
    prs.slides.add_slide(prs.slide_layouts[6])
    s = prs.slides.add_slide(prs.slide_layouts[5])
    s.shapes.title.text = "Numbers"
    t = s.shapes.add_table(2, 2, 0, 0, 3000000, 1000000).table
    for r, row in enumerate([("k", "v"), ("x", "1")]):
        for col, v in enumerate(row):
            t.cell(r, col).text = v
    s = prs.slides.add_slide(prs.slide_layouts[1])  # its text box stays empty
    s.shapes.title.text = SCRIPTS
    prs.save(OUT / "edge.pptx")


def big_pdf():
    (OUT / "corpus").mkdir(exist_ok=True)
    c = canvas.Canvas(str(OUT / "corpus/big.pdf"), pagesize=A4)
    for n in range(1, 2001):
        c.setFont("Helvetica", 9)
        c.drawString(72, 30, f"Page {n}")
        for i in range(55):
            c.drawString(72, 780 - i * 13, f"Page {n}, line {i}: the quick brown fox jumps over the lazy dog {n * i}.")
        if n % 20 == 0:
            noise = Image.effect_noise((600, 400), 60 + n % 50).convert("RGB")
            c.drawImage(ImageReader(noise), 72, 60, 200, 100)
        c.showPage()
    c.save()


if __name__ == "__main__":
    if "big" in sys.argv:
        big_pdf()
    else:
        for make in (docx, pdf, layout_pdf, encrypted_pdf, edge_docx, notes_docx, edge_xlsx, edge_pptx):
            make()
