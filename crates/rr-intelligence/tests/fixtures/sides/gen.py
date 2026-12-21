"""Generate test sides PDFs from script.json the way real-world tools produce them.

Variants (all share one screenplay layout so text content is identical):
  v1_base14      reportlab, standard Courier (simple literal strings)            - old Final Draft / PDF printers
  v2_ttf_subset  reportlab, embedded Liberation Mono TrueType subset               - most desktop screenwriting apps
  v3_chromium    Chromium print-to-PDF of HTML (Type0 / Identity-H hex glyphs)   - web tools (WriterDuet/Arc-style)
  v4_production  cover + v1 sides + call sheet, diagonal watermark, revision header, object streams
  v5_two_up      v4 sides imposed 2-up on landscape sheets
  v6_scanned     v4 rasterised at 150 dpi (image-only, like a photocopied/scanned set)
"""
import json, os, subprocess, sys, textwrap, html

from reportlab.lib.pagesizes import letter, landscape
from reportlab.pdfgen import canvas
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont

OUT = sys.argv[1]
S = json.load(open(os.path.join(os.path.dirname(__file__), 'script.json')))
TTF = '/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf'
LINES_PER_PAGE = 54
REV_DATE = '12/18/26'

# ---- screenplay layout -> pages of (x_inches, line_no, text)
X_ACTION, X_CHAR, X_PAREN, X_DIAL, X_SCN_L, X_SCN_R, X_REV = 1.5, 3.7, 3.1, 2.5, 0.75, 7.4, 7.85
W_ACTION, W_DIAL, W_PAREN, W_DUAL = 61, 35, 25, 24


def layout():
    pages, cur, y = [], [], 0

    def brk():
        nonlocal cur, y
        pages.append(cur); cur, y = [], 0

    def put(x, text, rev=False):
        nonlocal y
        cur.append((x, y, text))
        if rev:
            cur.append((X_REV, y, '*'))
        y += 1

    def blank():
        nonlocal y
        y += 1

    def need(n):
        if y + n > LINES_PER_PAGE:
            brk()

    def dialogue(e, rev):
        name = e['char'] + (' ' + e['ext'] if e.get('ext') else '')
        lines = [w for l in e['lines'] for w in textwrap.wrap(l, W_DIAL)]
        para = textwrap.wrap(e['paren'], W_PAREN) if e.get('paren') else []
        if e.get('more'):  # force a (MORE)/(CONT'D) page break inside this speech
            first = textwrap.wrap(e['lines'][0], W_DIAL)
            need(2 + len(para) + len(first))
            put(X_CHAR, name)
            for p in para: put(X_PAREN, p)
            for l in first: put(X_DIAL, l, rev)
            put(X_CHAR, '(MORE)')
            brk()
            put(X_CHAR, e['char'] + " (CONT'D)")
            for l in [w for l in e['lines'][1:] for w in textwrap.wrap(l, W_DIAL)]:
                put(X_DIAL, l, rev)
            blank(); return
        need(1 + len(para) + len(lines))
        put(X_CHAR, name, rev)
        for p in para: put(X_PAREN, p)
        for l in lines: put(X_DIAL, l, rev)
        blank()

    for sc in S['scenes']:
        need(4)
        cur.append((X_SCN_L, y, sc['num'])); cur.append((X_SCN_R, y, sc['num']))
        put(X_ACTION, sc['heading']); blank()
        for e in sc['elements']:
            rev = bool(e.get('revised'))
            if e['t'] == 'action':
                w = textwrap.wrap(e['text'], W_ACTION); need(len(w))
                for l in w: put(X_ACTION, l)
                blank()
            elif e['t'] == 'dialogue':
                dialogue(e, rev)
            elif e['t'] == 'dual':
                L, R = e['left'], e['right']
                need(3)
                cur.append((2.4, y, L['char'])); cur.append((5.4, y, R['char'])); y += 1
                ll = [w for l in L['lines'] for w in textwrap.wrap(l, W_DUAL)]
                rl = [w for l in R['lines'] for w in textwrap.wrap(l, W_DUAL)]
                for i in range(max(len(ll), len(rl))):
                    if i < len(ll): cur.append((1.6, y, ll[i]))
                    if i < len(rl): cur.append((4.6, y, rl[i]))
                    y += 1
                blank()
    pages.append(cur)
    return pages


PAGES = layout()


def header(n):
    return [(1.0, -3, f"{S['title']} - {S['revision']} REVISION - {REV_DATE}"), (7.0, -3, f'{n}.')]


# ---- reportlab renderers
def rl_pdf(path, font, extra_pages=False, watermark=False):
    c = canvas.Canvas(path, pagesize=letter)
    c.setTitle(f"{S['title']} sides")

    def text_page(items, size=12):
        c.setFont(font, size)
        for x, ln, t in items:
            c.drawString(x * 72, 792 - 72 - 12 - ln * 12, t)

    if extra_pages:
        c.setFont(font, 18)
        for i, l in enumerate(S['cover']):
            c.drawCentredString(306, 560 - i * 30, l)
        c.showPage()
    for n, p in enumerate(PAGES, 1):
        if watermark:
            c.saveState(); c.setFillGray(0.85); c.setFont(font, 34)
            c.translate(306, 396); c.rotate(45); c.drawCentredString(0, 0, S['watermark']); c.restoreState()
        c.setFillGray(0)
        text_page(header(n) + p)
        c.showPage()
    if extra_pages:
        text_page([(0.8, i * 2, l) for i, l in enumerate(S['callsheet'])], 11)
        c.showPage()
    c.save()


def chromium_pdf(path):
    css = """@page{size:8.5in 11in;margin:0} body{margin:0}
    .p{position:relative;width:8.5in;height:11in;page-break-after:always;font:12pt/12pt 'Courier Prime'}
    .l{position:absolute;white-space:pre}"""
    out = [f'<html><head><meta charset="utf-8"><style>{css}</style></head><body>']
    for n, p in enumerate(PAGES, 1):
        out.append('<div class="p">')
        for x, ln, t in header(n) + p:
            out.append(f'<div class="l" style="left:{x}in;top:{1 + (ln * 12) / 72}in">{html.escape(t)}</div>')
        out.append('</div>')
    out.append('</body></html>')
    hp = path + '.html'
    open(hp, 'w').write(''.join(out))
    js = ("const {chromium}=require('playwright');(async()=>{const b=await chromium.launch();"
          "const p=await b.newPage();await p.goto('file://" + hp + "');"
          "await p.pdf({path:'" + path + "',width:'8.5in',height:'11in',printBackground:true});await b.close()})()")
    subprocess.run(['node', '-e', js], check=True, cwd=os.path.dirname(os.path.abspath(__file__)))
    os.remove(hp)


def qt_pdf(path):
    """Qt/wkhtmltopdf: embedded CID TrueType, Identity-H, hex glyph ids (like Word/LibreOffice/FD exports)."""
    css = """@page{size:8.5in 11in;margin:0} body{margin:0}
    .p{position:relative;width:8.5in;height:11in;page-break-after:always;font-family:'Courier Prime';font-size:12pt;line-height:12pt}
    .l{position:absolute;white-space:pre}"""
    out = [f'<html><head><meta charset="utf-8"><style>{css}</style></head><body>']
    for n, p in enumerate(PAGES, 1):
        out.append('<div class="p">')
        for x, ln, t in header(n) + p:
            out.append(f'<div class="l" style="left:{x}in;top:{1 + (ln * 12) / 72}in">{html.escape(t)}</div>')
        out.append('</div>')
    hp = path + '.html'
    open(hp, 'w').write(''.join(out) + '</body></html>')
    subprocess.run(['wkhtmltopdf', '-q', '--page-size', 'Letter', '-T', '0', '-B', '0', '-L', '0', '-R', '0',
                    '--dpi', '96', hp, path], check=True, capture_output=True)
    os.remove(hp)


def two_up(src, dst, skip_first=1, skip_last=1):
    from pypdf import PdfReader, PdfWriter, Transformation, PageObject
    r = PdfReader(src); pages = r.pages[skip_first:len(r.pages) - skip_last]
    w = PdfWriter(); W, H = landscape(letter); s = 0.64
    for i in range(0, len(pages), 2):
        sheet = PageObject.create_blank_page(width=W, height=H)
        for j, pg in enumerate(pages[i:i + 2]):
            sheet.merge_transformed_page(pg, Transformation().scale(s).translate(36 + j * (W / 2), (H - 792 * s) / 2))
        w.add_page(sheet)
    w.write(dst)


if __name__ == '__main__':
    os.makedirs(OUT, exist_ok=True)
    pdfmetrics.registerFont(TTFont('LiberationMono', TTF))
    rl_pdf(f'{OUT}/v1_base14.pdf', 'Courier')
    rl_pdf(f'{OUT}/v2_ttf_subset.pdf', 'LiberationMono')
    qt_pdf(f'{OUT}/v3_qt_cid.pdf')
    rl_pdf(f'{OUT}/v4_raw.pdf', 'Courier', extra_pages=True, watermark=True)
    subprocess.run(['qpdf', '--object-streams=generate', '--compress-streams=y', f'{OUT}/v4_raw.pdf', f'{OUT}/v4_production.pdf'], check=True)
    os.remove(f'{OUT}/v4_raw.pdf')
    two_up(f'{OUT}/v4_production.pdf', f'{OUT}/v5_two_up.pdf')
    subprocess.run(['pdftoppm', '-r', '150', '-png', f'{OUT}/v4_production.pdf', f'{OUT}/scan'], check=True)
    import img2pdf, glob
    scans = sorted(glob.glob(f'{OUT}/scan-*.png'))
    open(f'{OUT}/v6_scanned.pdf', 'wb').write(img2pdf.convert(scans))
    for f in scans: os.remove(f)
    json.dump(PAGES, open(f'{OUT}/layout.json', 'w'))
    print('pages per set:', len(PAGES))
