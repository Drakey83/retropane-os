import pathlib,io
from PIL import Image
from playwright.sync_api import sync_playwright
t=pathlib.Path(__file__).resolve().parents[2]/('mockups')
js='\n'.join(open(f,encoding='utf-8').read() for f in [t/'icon_drafts.js']+sorted(t.glob('icon_drafts_*.js')))
with sync_playwright() as p:
    b=p.chromium.launch();g=b.new_page(viewport={'width':256,'height':256})
    pathlib.Path('chip.html').write_text('<body style="margin:0;background:transparent"><script>'+js+'\ndocument.write(`<svg width="256" height="256" viewBox="0 0 256 256" style="display:block">${ICONS["Flash storage"]}</svg>`)</script>',encoding='utf-8')
    g.goto(pathlib.Path('chip.html').resolve().as_uri());d=g.screenshot(omit_background=True,clip={'x':0,'y':0,'width':256,'height':256});b.close()
i=Image.open(io.BytesIO(d)).convert('RGBA');i=i.crop(i.getchannel('A').getbbox());s=max(i.size);o=Image.new('RGBA',(s,s));o.paste(i,((s-i.width)//2,(s-i.height)//2));o=o.resize((256,256),Image.LANCZOS);o.save('flash.png');o.save('flash.ico',sizes=[(x,x) for x in (16,24,32,48,64,96,128,256)]);print(o.getextrema())
