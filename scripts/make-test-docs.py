#!/usr/bin/env python3
"""Synthetic test documents for DocCtrl (no real files):  python3 -I scripts/make-test-docs.py <dir>

  multipage.pdf  12 pages: nested outline, internal and web links, a JavaScript link and a launch
                 link (which DocCtrl must not run), notes (text and highlight annotations), page labels
  large.pdf      600 pages with an outline every 50 pages
  form.pdf       a form: text, multi-line, check box, radio buttons, a list
  encrypted.pdf  RC4-128, user password "secret"
  comic.cbz      8 pictures in a zip
  book.epub      an EPUB 3 book: 3 chapters, a table of contents, a picture, links
  picture.png    one picture
"""
import hashlib, io, os, struct, sys, zipfile, zlib
from PIL import Image, ImageDraw

out = sys.argv[1]
os.makedirs(out, exist_ok=True)

def esc(s):
    return s.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)")

class PDF:
    def __init__(self):
        self.objs = []
    def reserve(self):
        self.objs.append(None)
        return len(self.objs)
    def set(self, n, body):
        self.objs[n - 1] = body if isinstance(body, bytes) else body.encode("latin-1")
    def add(self, body):
        n = self.reserve()
        self.set(n, body)
        return n
    def stream(self, data, extra=""):
        if isinstance(data, str):
            data = data.encode("latin-1")
        return self.add(b"<< /Length %d %s >>\nstream\n" % (len(data), extra.encode()) + data + b"\nendstream")
    def write(self, path, root, info=None, encrypt=None, file_id=b"0123456789abcdef"):
        b = io.BytesIO()
        b.write(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
        offs = []
        for i, body in enumerate(self.objs):
            offs.append(b.tell())
            b.write(b"%d 0 obj\n" % (i + 1) + body + b"\nendobj\n")
        x = b.tell()
        b.write(b"xref\n0 %d\n0000000000 65535 f \n" % (len(self.objs) + 1))
        for o in offs:
            b.write(b"%010d 00000 n \n" % o)
        trailer = "<< /Size %d /Root %d 0 R" % (len(self.objs) + 1, root)
        if info:
            trailer += " /Info %d 0 R" % info
        if encrypt:
            trailer += " /Encrypt %d 0 R" % encrypt
        trailer += " /ID [<%s> <%s>] >>" % (file_id.hex(), file_id.hex())
        b.write(b"trailer\n" + trailer.encode() + b"\nstartxref\n%d\n%%%%EOF\n" % x)
        open(path, "wb").write(b.getvalue())

LOREM = ("Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed do eiusmod tempor incididunt ut labore "
         "et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut "
         "aliquip ex ea commodo consequat. Duis aute irure dolor in reprehenderit in voluptate velit esse cillum "
         "dolore eu fugiat nulla pariatur.").split()

def para(words, width=78):
    lines, cur = [], ""
    for w in words:
        if len(cur) + len(w) + 1 > width:
            lines.append(cur)
            cur = w
        else:
            cur = (cur + " " + w).strip()
    if cur:
        lines.append(cur)
    return lines

def page_text(title, n, extra_lines=()):
    ops = ["BT /F2 22 Tf 72 740 Td (%s) Tj ET" % esc(title)]
    y = 700
    for k in range(4):
        for line in para(LOREM[k * 7:] + LOREM[:k * 7]) + [""]:
            ops.append("BT /F1 11 Tf 72 %d Td (%s) Tj ET" % (y, esc(line)))
            y -= 15
    for line in extra_lines:
        ops.append("BT /F1 12 Tf 72 %d Td (%s) Tj ET" % (y, esc(line)))
        y -= 22
    ops.append("BT /F1 9 Tf 290 40 Td (%d) Tj ET" % n)
    return "\n".join(ops)

def fonts(pdf):
    f1 = pdf.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>")
    f2 = pdf.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>")
    return "<< /Font << /F1 %d 0 R /F2 %d 0 R >> >>" % (f1, f2)

def make_pages(pdf, count, contents, annots=None, size=(612, 792)):
    pages_n = pdf.reserve()
    res = fonts(pdf)
    kids = []
    for i in range(count):
        c = pdf.stream(contents(i))
        a = (annots or {}).get(i, [])
        ann = " /Annots [%s]" % " ".join("%d 0 R" % x for x in a) if a else ""
        kids.append(pdf.add("<< /Type /Page /Parent %d 0 R /MediaBox [0 0 %d %d] /Contents %d 0 R /Resources %s%s >>" % (pages_n, size[0], size[1], c, res, ann)))
    pdf.set(pages_n, "<< /Type /Pages /Count %d /Kids [%s] >>" % (count, " ".join("%d 0 R" % k for k in kids)))
    return pages_n, kids

def outline(pdf, items):
    """items: [(title, page_obj, [children...])]"""
    root = pdf.reserve()
    def build(parent, its):
        nums = [pdf.reserve() for _ in its]
        total = 0
        for i, (title, page, kids) in enumerate(its):
            d = "<< /Title (%s) /Parent %d 0 R /Dest [%d 0 R /XYZ 0 792 0]" % (esc(title), parent, page)
            if i > 0:
                d += " /Prev %d 0 R" % nums[i - 1]
            if i + 1 < len(nums):
                d += " /Next %d 0 R" % nums[i + 1]
            sub = 0
            if kids:
                first, last, sub = build(nums[i], kids)
                d += " /First %d 0 R /Last %d 0 R /Count %d" % (first, last, sub)
            pdf.set(nums[i], d + " >>")
            total += 1 + sub
        return nums[0], nums[-1], total
    first, last, total = build(root, items)
    pdf.set(root, "<< /Type /Outlines /First %d 0 R /Last %d 0 R /Count %d >>" % (first, last, total))
    return root

# ---------- multipage.pdf ----------
pdf = PDF()
annots = {}
pages_ref = {}
link_go = pdf.reserve()
link_web = pdf.reserve()
link_js = pdf.reserve()
link_launch = pdf.reserve()
note = pdf.reserve()
hl = pdf.reserve()
annots[0] = [link_go, link_web, link_js, link_launch, note, hl]
extra = {0: ["Go to chapter 3 (page 6)", "Visit example.org", "Run a script (must not run)", "Start a program (must not run)"]}
pages_n, kids = make_pages(pdf, 12, lambda i: page_text("Chapter %d" % (i // 2 + 1) if i % 2 == 0 else "Chapter %d, part two" % (i // 2 + 1), i + 1, extra.get(i, ())), annots)
y = [700 - 4 * 15 * 4 - 15 * 4 - 22 * k for k in range(4)]
y0 = 700 - (len(para(LOREM)) + 1) * 4 * 15
ys = [y0 - 22 * k for k in range(4)]
pdf.set(link_go, "<< /Type /Annot /Subtype /Link /Rect [70 %d 300 %d] /Border [0 0 0] /Dest [%d 0 R /XYZ 0 792 0] >>" % (ys[0] - 4, ys[0] + 12, kids[5]))
pdf.set(link_web, "<< /Type /Annot /Subtype /Link /Rect [70 %d 300 %d] /Border [0 0 0] /A << /S /URI /URI (https://example.org/docctrl-test) >> >>" % (ys[1] - 4, ys[1] + 12))
pdf.set(link_js, "<< /Type /Annot /Subtype /Link /Rect [70 %d 300 %d] /Border [0 0 0] /A << /S /JavaScript /JS (app.alert\\('hello'\\);) >> >>" % (ys[2] - 4, ys[2] + 12))
pdf.set(link_launch, "<< /Type /Annot /Subtype /Link /Rect [70 %d 300 %d] /Border [0 0 0] /A << /S /Launch /F (/bin/true) >> >>" % (ys[3] - 4, ys[3] + 12))
pdf.set(note, "<< /Type /Annot /Subtype /Text /Rect [500 740 520 760] /Contents (A note on the first page: this is a test comment.) /T (Alex) /Name /Comment /C [1 0.8 0] >>")
pdf.set(hl, "<< /Type /Annot /Subtype /Highlight /Rect [70 736 200 764] /QuadPoints [72 762 198 762 72 738 198 738] /Contents (Highlighted title) /T (Alex) /C [1 1 0] >>")
ol = outline(pdf, [("Chapter %d" % (c + 1), kids[c * 2], [("Part two", kids[c * 2 + 1], [])]) for c in range(6)])
labels = pdf.add("<< /Nums [0 << /S /r >> 2 << /S /D >> ] >>")
info = pdf.add("<< /Title (DocCtrl test document) /Author (Alex Example) /Subject (Synthetic test) /Keywords (test, pdf) /Creator (make-test-docs.py) /Producer (hand-written PDF) /CreationDate (D:20260102103000+01'00') >>")
root = pdf.add("<< /Type /Catalog /Pages %d 0 R /Outlines %d 0 R /PageMode /UseOutlines /PageLabels %d 0 R /OpenAction << /S /JavaScript /JS (app.alert\\('open'\\);) >> >>" % (pages_n, ol, labels))
pdf.write(os.path.join(out, "multipage.pdf"), root, info)

# ---------- large.pdf ----------
pdf = PDF()
N = 600
pages_n, kids = make_pages(pdf, N, lambda i: "BT /F2 64 Tf 200 600 Td (%d) Tj ET\n" % (i + 1) + "\n".join("BT /F1 10 Tf 72 %d Td (Line %d of page %d: %s) Tj ET" % (560 - 14 * k, k + 1, i + 1, esc(" ".join(LOREM[k % 20:k % 20 + 8]))) for k in range(30)))
ol = outline(pdf, [("Part %d (pages %d-%d)" % (k + 1, k * 50 + 1, k * 50 + 50), kids[k * 50], []) for k in range(N // 50)])
root = pdf.add("<< /Type /Catalog /Pages %d 0 R /Outlines %d 0 R >>" % (pages_n, ol))
pdf.write(os.path.join(out, "large.pdf"), root)

# ---------- form.pdf ----------
pdf = PDF()
res = fonts(pdf)
helv = pdf.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>")
dr = "<< /Font << /Helv %d 0 R >> >>" % helv
page = pdf.reserve()
def ap(w, h, content=""):
    return pdf.stream(content, "/Type /XObject /Subtype /Form /BBox [0 0 %d %d] /Resources %s" % (w, h, dr))
fields = []
def widget(body):
    n = pdf.add(body + " /P %d 0 R >>" % page)
    fields.append(n)
    return n
f_name = widget("<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /TU (Your name) /V (Alex) /DA (/Helv 12 Tf 0 g) /Rect [200 680 500 704] /F 4 /MK << /BC [0 0 0] >>")
f_notes = widget("<< /Type /Annot /Subtype /Widget /FT /Tx /Ff 4096 /T (notes) /TU (Notes) /V () /DA (/Helv 11 Tf 0 g) /Rect [200 560 500 660] /F 4 /MK << /BC [0 0 0] >>")
on = ap(16, 16, "q 0 g BT /ZaDb 14 Tf 2 3 Td (4) Tj ET Q")
off = ap(16, 16, "")
f_check = widget("<< /Type /Annot /Subtype /Widget /FT /Btn /T (agree) /TU (I agree) /V /Off /AS /Off /Rect [200 520 216 536] /F 4 /MK << /BC [0 0 0] >> /AP << /N << /Yes %d 0 R /Off %d 0 R >> >> /DA (/ZaDb 0 Tf 0 g)" % (on, off))
radio_parent = pdf.reserve()
r1 = pdf.add("<< /Type /Annot /Subtype /Widget /Parent %d 0 R /Rect [200 470 216 486] /F 4 /AS /Off /MK << /BC [0 0 0] >> /AP << /N << /small %d 0 R /Off %d 0 R >> >> /P %d 0 R >>" % (radio_parent, on, off, page))
r2 = pdf.add("<< /Type /Annot /Subtype /Widget /Parent %d 0 R /Rect [260 470 276 486] /F 4 /AS /Off /MK << /BC [0 0 0] >> /AP << /N << /large %d 0 R /Off %d 0 R >> >> /P %d 0 R >>" % (radio_parent, on, off, page))
pdf.set(radio_parent, "<< /FT /Btn /Ff 49152 /T (size) /TU (Size) /V /Off /Kids [%d 0 R %d 0 R] >>" % (r1, r2))
f_choice = widget("<< /Type /Annot /Subtype /Widget /FT /Ch /Ff 131072 /T (colour) /TU (Favourite colour) /Opt [(Red) (Green) (Blue)] /V (Green) /DA (/Helv 12 Tf 0 g) /Rect [200 410 400 434] /F 4 /MK << /BC [0 0 0] >>")
content = "\n".join([
    "BT /F2 20 Tf 72 740 Td (A test form) Tj ET",
    "BT /F1 12 Tf 72 686 Td (Name) Tj ET",
    "BT /F1 12 Tf 72 640 Td (Notes) Tj ET",
    "BT /F1 12 Tf 72 524 Td (I agree) Tj ET",
    "BT /F1 12 Tf 72 474 Td (Size) Tj ET BT /F1 10 Tf 220 474 Td (small) Tj ET BT /F1 10 Tf 280 474 Td (large) Tj ET",
    "BT /F1 12 Tf 72 416 Td (Colour) Tj ET",
])
c = pdf.stream(content)
widgets = [f_name, f_notes, f_check, r1, r2, f_choice]
pages_n = pdf.reserve()
pdf.set(page, "<< /Type /Page /Parent %d 0 R /MediaBox [0 0 612 792] /Contents %d 0 R /Resources %s /Annots [%s] >>" % (pages_n, c, res, " ".join("%d 0 R" % w for w in widgets)))
pdf.set(pages_n, "<< /Type /Pages /Count 1 /Kids [%d 0 R] >>" % page)
zadb = pdf.add("<< /Type /Font /Subtype /Type1 /BaseFont /ZapfDingbats >>")
acro = pdf.add("<< /Fields [%d 0 R %d 0 R %d 0 R %d 0 R %d 0 R] /NeedAppearances true /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv %d 0 R /ZaDb %d 0 R >> >> >>" % (f_name, f_notes, f_check, radio_parent, f_choice, helv, zadb))
root = pdf.add("<< /Type /Catalog /Pages %d 0 R /AcroForm %d 0 R >>" % (pages_n, acro))
pdf.write(os.path.join(out, "form.pdf"), root)

# ---------- encrypted.pdf (Standard security handler, RC4 128, revision 3) ----------
def rc4(key, data):
    s = list(range(256))
    j = 0
    for i in range(256):
        j = (j + s[i] + key[i % len(key)]) % 256
        s[i], s[j] = s[j], s[i]
    i = j = 0
    out = bytearray()
    for c in data:
        i = (i + 1) % 256
        j = (j + s[i]) % 256
        s[i], s[j] = s[j], s[i]
        out.append(c ^ s[(s[i] + s[j]) % 256])
    return bytes(out)
PAD = bytes.fromhex("28BF4E5E4E758A4164004E56FFFA01082E2E00B6D0683E802F0CA9FE6453697A")
def pad(pw):
    return (pw.encode() + PAD)[:32]
user_pw, owner_pw, P, fid = "secret", "owner-secret", -3904, b"docctrl-enc-0001"
k = hashlib.md5(pad(owner_pw)).digest()
for _ in range(50):
    k = hashlib.md5(k).digest()
O = rc4(k, pad(user_pw))
for i in range(1, 20):
    O = rc4(bytes(b ^ i for b in k), O)
key = hashlib.md5(pad(user_pw) + O + struct.pack("<i", P) + fid).digest()
for _ in range(50):
    key = hashlib.md5(key[:16]).digest()
key = key[:16]
U = rc4(key, hashlib.md5(PAD + fid).digest())
for i in range(1, 20):
    U = rc4(bytes(b ^ i for b in key), U)
U += bytes(16)
pdf = PDF()
def enc_stream(n_obj, data):
    ok = hashlib.md5(key + struct.pack("<I", n_obj)[:3] + b"\0\0").digest()[:16]
    return rc4(ok, data)
res = fonts(pdf)
pages_n = pdf.reserve()
kids = []
for i in range(3):
    n = pdf.reserve()
    data = page_text("Protected page %d" % (i + 1), i + 1, ["The password was right."]).encode("latin-1")
    pdf.set(n, b"<< /Length %d >>\nstream\n" % len(data) + enc_stream(n, data) + b"\nendstream")
    kids.append(pdf.add("<< /Type /Page /Parent %d 0 R /MediaBox [0 0 595 842] /Contents %d 0 R /Resources %s >>" % (pages_n, n, res)))
pdf.set(pages_n, "<< /Type /Pages /Count 3 /Kids [%s] >>" % " ".join("%d 0 R" % k for k in kids))
encd = pdf.add("<< /Filter /Standard /V 2 /R 3 /Length 128 /P %d /O <%s> /U <%s> >>" % (P, O.hex(), U.hex()))
root = pdf.add("<< /Type /Catalog /Pages %d 0 R >>" % pages_n)
pdf.write(os.path.join(out, "encrypted.pdf"), root, encrypt=encd, file_id=fid)

# ---------- comic.cbz and picture.png ----------
def picture(i, w=800, h=1200):
    im = Image.new("RGB", (w, h), (250, 248, 240))
    d = ImageDraw.Draw(im)
    colours = [(220, 70, 60), (60, 120, 220), (60, 170, 90), (230, 170, 40)]
    for p in range(4):
        x0, y0 = 30 + (p % 2) * (w // 2), 30 + (p // 2) * (h // 2)
        d.rectangle([x0, y0, x0 + w // 2 - 60, y0 + h // 2 - 60], outline=(20, 20, 20), width=6, fill=tuple(min(255, c + 30 * ((i + p) % 3)) for c in colours[(i + p) % 4]))
        d.ellipse([x0 + 60, y0 + 80, x0 + 200, y0 + 220], fill=(255, 255, 255), outline=(0, 0, 0), width=4)
    d.text((w // 2 - 20, h - 26), "page %d" % (i + 1), fill=(0, 0, 0))
    return im
with zipfile.ZipFile(os.path.join(out, "comic.cbz"), "w", zipfile.ZIP_STORED) as z:
    for i in range(8):
        b = io.BytesIO()
        if i % 2:
            picture(i).save(b, "JPEG", quality=85)
            z.writestr("Comic/page%d.jpg" % (i + 1), b.getvalue())
        else:
            picture(i).save(b, "PNG")
            z.writestr("Comic/page%d.png" % (i + 1), b.getvalue())
    z.writestr("Comic/info.txt", "not a page")
picture(0, 1200, 800).save(os.path.join(out, "picture.png"))

# ---------- book.epub ----------
cover = io.BytesIO()
picture(3, 400, 600).save(cover, "PNG")
chapters = []
for c in range(3):
    body = "<h1 id=\"c%d\">Chapter %d</h1>\n" % (c + 1, c + 1)
    for p in range(12):
        body += "<p>%s <b>bold words</b> and <i>italic words</i>, paragraph %d.</p>\n" % (" ".join(LOREM[(p * 5) % 40:] + LOREM[:(p * 5) % 40]), p + 1)
    if c == 0:
        body += "<p><img src=\"../images/cover.png\" alt=\"A test picture\"/></p>\n<ul><li>First point</li><li>Second point with a <a href=\"ch3.xhtml#c3\">link to chapter 3</a></li></ul>\n<blockquote><p>A quoted line.</p></blockquote>\n<pre>code block\n  indented</pre>\n<p>Web: <a href=\"https://example.org/book\">example.org</a></p>\n"
    chapters.append("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>Chapter %d</title><style>p{color:red}</style><script>alert(1)</script></head><body>%s</body></html>" % (c + 1, body))
with zipfile.ZipFile(os.path.join(out, "book.epub"), "w") as z:
    z.writestr(zipfile.ZipInfo("mimetype"), "application/epub+zip", compress_type=zipfile.ZIP_STORED)
    z.writestr("META-INF/container.xml", "<?xml version=\"1.0\"?><container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>")
    items = "".join("<item id=\"ch%d\" href=\"text/ch%d.xhtml\" media-type=\"application/xhtml+xml\"/>" % (i + 1, i + 1) for i in range(3))
    spine = "".join("<itemref idref=\"ch%d\"/>" % (i + 1) for i in range(3))
    z.writestr("OEBPS/content.opf", "<?xml version=\"1.0\"?><package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>The Test Book</dc:title><dc:creator>Alex Example</dc:creator><dc:language>en</dc:language><dc:publisher>Nobody</dc:publisher><dc:description>A &lt;b&gt;synthetic&lt;/b&gt; book for tests.</dc:description></metadata><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item id=\"img\" href=\"images/cover.png\" media-type=\"image/png\"/>%s</manifest><spine>%s</spine></package>" % (items, spine))
    z.writestr("OEBPS/nav.xhtml", "<?xml version=\"1.0\"?><html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><body><nav epub:type=\"toc\"><ol>%s</ol></nav></body></html>" % "".join("<li><a href=\"text/ch%d.xhtml\">Chapter %d</a></li>" % (i + 1, i + 1) for i in range(3)))
    z.writestr("OEBPS/images/cover.png", cover.getvalue())
    for i, ch in enumerate(chapters):
        z.writestr("OEBPS/text/ch%d.xhtml" % (i + 1), ch)
print("written to", out)
