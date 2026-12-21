from base64 import b64encode
from pathlib import Path
import sys
root = Path(__file__).resolve().parents[1]
html = (root/'docs/guide.html').read_text(encoding='utf-8')
for filename in ('home.png','selection.png','queue.png'):
    encoded = b64encode((root/'docs/images'/filename).read_bytes()).decode()
    html=html.replace('images/'+filename,'data:image/png;base64,'+encoded)
file = root/'src-tauri/bin/guide.html'
file.parent.mkdir(exist_ok=True,parents=True)
file.write_text(html,encoding='utf-8')
if '--html-only' in sys.argv: sys.exit(0)
from playwright.sync_api import sync_playwright
out = root/'output/pdf'
out.mkdir(parents=True,exist_ok=True)
with sync_playwright() as pw:
    browser=pw.chromium.launch(channel='chrome',headless=True)
    page=browser.new_page()
    page.goto(file.as_uri())
    page.emulate_media(media='print')
    print('Bottom margins',page.locator('section').evaluate_all('ss=>ss.map(s=>s.lastElementChild.getBoundingClientRect().top-s.lastElementChild.previousElementSibling.getBoundingClientRect().bottom)'))
    page.pdf(path=out/'BiliAudio-操作手册.pdf',print_background=True,prefer_css_page_size=True)
    browser.close()
