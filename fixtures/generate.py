"""Regenerates the small synthetic fixtures used by the integration tests.

Requires: python-docx, python-pptx, openpyxl, Pillow, reportlab.  From the repo root:
    python fixtures/generate.py
    python fixtures/generate.py big     # corpus/big.pdf: 2000 pages, not committed
"""
import base64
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


def tworows_pdf():
    """Two rows of a table without rules: each name keeps its figure."""
    c = canvas.Canvas(str(OUT / "tworows.pdf"), pagesize=A4)
    c.setFont("Helvetica", 11)
    for i in range(6):
        c.drawString(72, 700 - i * 30, "Lock the gate at six.")
    c.drawString(72, 520, "Item")
    c.drawString(500, 520, "Amount")
    c.drawString(72, 500, "Part A")
    c.drawString(519, 500, "558")
    c.save()


def short_pages_pdf():
    """Pages whose text ends early, with the page number right under it, far from the edge."""
    c = canvas.Canvas(str(OUT / "short_pages.pdf"), pagesize=A4)
    for page in range(3):
        c.setFont("Helvetica", 11)
        for i in range(12 + page):
            c.drawString(72, 760 - i * 14, "The report speaks about the sales of the year and about what they cost.")
        c.drawCentredString(297, 732 - (12 + page) * 14, f"F-{41 + page}")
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


def shown_xlsx():
    """What the sheet shows: no phonetic reading, a threaded comment, split comment runs."""
    path = OUT / "shown.xlsx"
    wb = Workbook()
    ws = wb.active
    ws.title = "S"
    ws["A1"] = "静岡県"
    ws["B1"] = "削除"
    ws["C1"] = 7
    ws["A1"].comment = Comment("placeholder", "Kim")
    ws["B1"].comment = Comment("placeholder", "Lee")
    wb.save(path)
    _shown_xlsx_parts(path)


def hidden_rows_xlsx():
    """A sheet that is shown, with a hidden row and a hidden column."""
    wb = Workbook()
    ws = wb.active
    ws.title = "Stock"
    ws.append(["Item", "Cost", "Price"])
    ws.append(["Bolt", 1, 2])
    ws.append(["Nut", 3, 4])
    ws.append(["Total", 4, 6])
    ws.row_dimensions[3].hidden = True
    ws.column_dimensions["B"].hidden = True
    wb.save(OUT / "hidden_rows.xlsx")


def _shown_xlsx_parts(path):
    """openpyxl writes neither phonetic readings nor threaded comments: add those parts."""
    main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    rel_pkg = "http://schemas.openxmlformats.org/package/2006/relationships"
    rel_tc = "http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments"
    ct = "http://schemas.openxmlformats.org/package/2006/content-types"
    with zipfile.ZipFile(path) as z:
        parts = {name: z.read(name) for name in z.namelist()}

    parts["xl/sharedStrings.xml"] = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<sst xmlns="{main}" count="3" uniqueCount="3">'
        "<si/>"
        '<si><t>静岡県</t><rPh sb="0" eb="3"><t>シズオカケン</t></rPh><phoneticPr fontId="0"/></si>'
        '<si><t>削除</t><rPh sb="0" eb="2"><t>サクジョ</t></rPh><phoneticPr fontId="0"/></si>'
        "</sst>"
    ).encode()

    sheet = ET.fromstring(parts["xl/worksheets/sheet1.xml"])
    ns = {"m": main}
    for cell, idx in (("A1", "1"), ("B1", "2")):
        c = sheet.find(f'.//m:c[@r="{cell}"]', ns)
        c.set("t", "s")
        for child in list(c):
            if child.tag in (f"{{{main}}}v", f"{{{main}}}is"):
                c.remove(child)
        ET.SubElement(c, f"{{{main}}}v").text = idx
    parts["xl/worksheets/sheet1.xml"] = ET.tostring(sheet, xml_declaration=True, encoding="UTF-8")

    comments = ET.fromstring(parts["xl/comments/comment1.xml"])
    for comment in comments.find(f"{{{main}}}commentList"):
        text = comment.find(f"{{{main}}}text")
        for child in list(text):
            text.remove(child)
        if comment.get("ref") == "A1":
            ET.SubElement(text, f"{{{main}}}t").text = (
                "[Threaded comment]\n\n"
                "Your version of Excel allows you to read this threaded comment.\n\n"
                "Comment:\n    Which city?"
            )
        else:
            r1 = ET.SubElement(text, f"{{{main}}}r")
            ET.SubElement(r1, f"{{{main}}}t").text = "Lee:"
            r2 = ET.SubElement(text, f"{{{main}}}r")
            t2 = ET.SubElement(r2, f"{{{main}}}t")
            t2.set("{http://www.w3.org/XML/1998/namespace}space", "preserve")
            t2.text = "\nsure?"
    parts["xl/comments/comment1.xml"] = ET.tostring(comments, xml_declaration=True, encoding="UTF-8")

    parts["xl/persons/person.xml"] = (
        f'<personList xmlns="{rel_tc}">'
        '<person displayName="Kim" id="{A}" userId="kim" providerId="None"/>'
        "</personList>"
    ).encode()
    parts["xl/threadedComments/threadedComment1.xml"] = (
        f'<ThreadedComments xmlns="{rel_tc}">'
        '<threadedComment ref="A1" dT="2026-12-27T00:00:00.00" personId="{A}" id="{1}">'
        "<text>Which city?</text></threadedComment></ThreadedComments>"
    ).encode()

    parts["xl/_rels/workbook.xml.rels"] = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<Relationships xmlns="{rel_pkg}">'
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>'
        '<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>'
        '<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="theme/theme1.xml"/>'
        '<Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>'
        '<Relationship Id="rId5" Type="http://schemas.microsoft.com/office/2017/10/relationships/person" Target="persons/person.xml"/>'
        "</Relationships>"
    ).encode()

    sheet_rels = ET.fromstring(parts["xl/worksheets/_rels/sheet1.xml.rels"])
    ET.SubElement(
        sheet_rels,
        f"{{{rel_pkg}}}Relationship",
        {
            "Id": "rIdThread",
            "Type": "http://schemas.microsoft.com/office/2017/10/relationships/threadedComment",
            "Target": "../threadedComments/threadedComment1.xml",
        },
    )
    parts["xl/worksheets/_rels/sheet1.xml.rels"] = ET.tostring(
        sheet_rels, xml_declaration=True, encoding="UTF-8"
    )

    types = ET.fromstring(parts["[Content_Types].xml"])
    if not any(el.get("PartName") == "/xl/sharedStrings.xml" for el in types):
        ET.SubElement(
            types,
            f"{{{ct}}}Override",
            {
                "PartName": "/xl/sharedStrings.xml",
                "ContentType": "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml",
            },
        )
    for part, ctype in (
        ("/xl/persons/person.xml", "application/vnd.ms-excel.person+xml"),
        (
            "/xl/threadedComments/threadedComment1.xml",
            "application/vnd.ms-excel.threadedcomments+xml",
        ),
    ):
        ET.SubElement(types, f"{{{ct}}}Override", {"PartName": part, "ContentType": ctype})
    parts["[Content_Types].xml"] = ET.tostring(types, xml_declaration=True, encoding="UTF-8")

    with zipfile.ZipFile(path, "w") as z:
        for name, data in parts.items():
            z.writestr(name, data)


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


NS = """xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
 xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
 xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
 xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
 xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
 xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
 xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
 xmlns:xlink="http://www.w3.org/1999/xlink"
 xmlns:dc="http://purl.org/dc/elements/1.1/"
 xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0"
 xmlns:presentation="urn:oasis:names:tc:opendocument:xmlns:presentation:1.0"
 office:version="1.3\""""


def odf_package(name, mime, content, styles=None, meta=None, files=()):
    with zipfile.ZipFile(OUT / name, "w") as z:
        info = zipfile.ZipInfo("mimetype")
        info.compress_type = zipfile.ZIP_STORED
        z.writestr(info, mime)
        z.writestr("content.xml", content)
        if styles:
            z.writestr("styles.xml", styles)
        if meta:
            z.writestr("meta.xml", meta)
        for arc, data in files:
            z.writestr(arc, data)


def elements_html():
    b64 = base64.b64encode(RED).decode()
    (OUT / "elements.html").write_text(
        f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Introduction</title>
<meta name="author" content="Novastera">
<meta name="description" content="HTML elements">
<meta name="keywords" content="html, tables">
</head>
<body>
<header>Page head</header>
<h1>Introduction</h1>
<p>Text before the figure.</p>
<p><img alt="red" src="data:image/png;base64,{b64}"></p>
<p>Text after the figure.</p>
<ul>
<li>one<ol><li>nested</li></ol></li>
<li>two</li>
</ul>
<table>
<caption>Data</caption>
<tr><th>Name</th><th colspan="2">wide</th></tr>
<tr><td>alpha</td><td>1</td><td>end</td></tr>
</table>
<pre><code>if a &lt; b:
    swap(a, b)</code></pre>
<blockquote>A quoted line.</blockquote>
<footer>Page foot</footer>
<img alt="remote" src="https://example.invalid/a.png">
</body>
</html>
""",
        encoding="utf-8",
    )


def elements_odt():
    content = f"""<?xml version="1.0" encoding="UTF-8"?>
<office:document-content {NS}>
<office:automatic-styles>
<text:list-style style:name="L1">
<text:list-level-style-bullet text:level="1" text:bullet-char="•"/>
<text:list-level-style-number text:level="2" style:num-format="1" style:num-suffix="." text:start-value="1"/>
</text:list-style>
</office:automatic-styles>
<office:body><office:text>
<text:h text:outline-level="1">Introduction</text:h>
<text:p>Text before the figure.</text:p>
<text:p><draw:frame draw:name="fig" svg:width="1in" svg:height="1in"><draw:image xlink:href="Pictures/red.png"/></draw:frame></text:p>
<text:p>Text after the figure.<text:note text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>A footnote.</text:p></text:note-body></text:note></text:p>
<text:list text:style-name="L1">
<text:list-item><text:p>one</text:p>
<text:list><text:list-item><text:p>nested</text:p></text:list-item></text:list>
</text:list-item>
<text:list-item><text:p>two</text:p></text:list-item>
</text:list>
<table:table table:name="Data">
<table:table-header-rows><table:table-row>
<table:table-cell><text:p>Name</text:p></table:table-cell>
<table:table-cell table:number-columns-spanned="2"><text:p>wide</text:p></table:table-cell>
<table:covered-table-cell/>
</table:table-row></table:table-header-rows>
<table:table-row>
<table:table-cell><text:p>alpha</text:p></table:table-cell>
<table:table-cell office:value-type="float" office:value="1"><text:p>1</text:p></table:table-cell>
<table:table-cell><text:p>end</text:p></table:table-cell>
</table:table-row>
</table:table>
<text:p text:style-name="Preformatted_20_Text">if a &lt; b:<text:line-break/>swap(a, b)</text:p>
</office:text></office:body></office:document-content>
"""
    styles = f"""<?xml version="1.0" encoding="UTF-8"?>
<office:document-styles {NS}>
<office:master-styles>
<style:master-page style:name="Standard">
<style:header><text:p>Notes header</text:p></style:header>
<style:footer><text:p>Notes footer</text:p></style:footer>
</style:master-page>
</office:master-styles>
</office:document-styles>
"""
    meta = f"""<?xml version="1.0" encoding="UTF-8"?>
<office:document-meta {NS}><office:meta>
<dc:title>Introduction</dc:title>
<dc:creator>Novastera</dc:creator>
<meta:creation-date>2026-12-28T00:00:00</meta:creation-date>
</office:meta></office:document-meta>
"""
    odf_package(
        "elements.odt",
        "application/vnd.oasis.opendocument.text",
        content,
        styles,
        meta,
        [("Pictures/red.png", RED)],
    )


def elements_ods():
    content = f"""<?xml version="1.0" encoding="UTF-8"?>
<office:document-content {NS}>
<office:body><office:spreadsheet>
<table:table table:name="Prix">
<table:table-header-rows><table:table-row>
<table:table-cell office:value-type="string"><text:p>Item</text:p></table:table-cell>
<table:table-cell office:value-type="string"><text:p>Qty</text:p></table:table-cell>
</table:table-row></table:table-header-rows>
<table:table-row>
<table:table-cell office:value-type="string"><text:p>Bolt</text:p></table:table-cell>
<table:table-cell office:value-type="float" office:value="3"><text:p>3</text:p></table:table-cell>
</table:table-row>
</table:table>
<table:table table:name="Data">
<table:table-row>
<table:table-cell office:value-type="float" office:value="7"><text:p>7</text:p></table:table-cell>
</table:table-row>
</table:table>
</office:spreadsheet></office:body></office:document-content>
"""
    odf_package("elements.ods", "application/vnd.oasis.opendocument.spreadsheet", content)


def elements_odp():
    content = f"""<?xml version="1.0" encoding="UTF-8"?>
<office:document-content {NS}>
<office:body><office:presentation>
<presentation:footer-decl presentation:name="ftr">Slide foot</presentation:footer-decl>
<draw:page draw:name="Plan" presentation:use-footer-name="ftr">
<draw:frame presentation:class="title"><draw:text-box><text:p>Plan</text:p></draw:text-box></draw:frame>
<draw:frame presentation:class="outline"><draw:text-box>
<text:list>
<text:list-item><text:p>outer</text:p>
<text:list><text:list-item><text:p>inner</text:p></text:list-item></text:list>
</text:list-item>
</text:list>
</draw:text-box></draw:frame>
<draw:frame draw:name="pic"><draw:image xlink:href="Pictures/red.png"/></draw:frame>
<presentation:notes><draw:page>
<draw:frame presentation:class="notes"><draw:text-box><text:p>Say hello first.</text:p></draw:text-box></draw:frame>
</draw:page></presentation:notes>
</draw:page>
<draw:page draw:name="Numbers">
<draw:frame presentation:class="title"><draw:text-box><text:p>Numbers</text:p></draw:text-box></draw:frame>
<draw:frame><draw:text-box>
<table:table>
<table:table-row>
<table:table-cell><text:p>k</text:p></table:table-cell>
<table:table-cell><text:p>v</text:p></table:table-cell>
</table:table-row>
<table:table-row>
<table:table-cell><text:p>x</text:p></table:table-cell>
<table:table-cell office:value-type="float" office:value="1"><text:p>1</text:p></table:table-cell>
</table:table-row>
</table:table>
</draw:text-box></draw:frame>
</draw:page>
</office:presentation></office:body></office:document-content>
"""
    meta = f"""<?xml version="1.0" encoding="UTF-8"?>
<office:document-meta {NS}><office:meta><dc:title>Plan</dc:title></office:meta></office:document-meta>
"""
    odf_package(
        "elements.odp",
        "application/vnd.oasis.opendocument.presentation",
        content,
        meta=meta,
        files=[("Pictures/red.png", RED)],
    )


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
        for make in (
            docx,
            pdf,
            layout_pdf,
            tworows_pdf,
            short_pages_pdf,
            encrypted_pdf,
            edge_docx,
            notes_docx,
            edge_xlsx,
            shown_xlsx,
            hidden_rows_xlsx,
            edge_pptx,
            elements_html,
            elements_odt,
            elements_ods,
            elements_odp,
        ):
            make()
