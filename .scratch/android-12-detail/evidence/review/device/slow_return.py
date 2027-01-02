# similar project on a slow line, out of order, back again; then another file of the same release
from h import *
a=App(); a.until("!!document.querySelector('.detail-page')")
B=f"{M}.querySelector('.readme-page .readme-markdown-body')"; V=f"[...{M}.querySelectorAll('.readme-heading .segmented-item')]"
state=lambda: a.js(f"(()=>{{const m={M};const v={V};return {{title:m.querySelector('h1,h2')?.innerText,repo:[...m.querySelectorAll('a,button')].map(e=>e.innerText).find(x=>/^[\\w.-]+\\/[\\w.-]+/.test(x)),icon:(m.querySelector('.app-icon img,.detail-identity img')?.src||'').length,readme:m.querySelector('.readme-page .readme-markdown-body')?.innerText.slice(0,60),lang:v.find(e=>e.ariaPressed==='true')?.innerText,apk:[...m.querySelectorAll('.apk-options li')].map(e=>e.innerText.replace(/\\n/g,'|').slice(0,60)),scroll:Math.round(m.scrollTop),busy:!!m.querySelector('.icon-spin')}}}})()")
a.until(f"!!{B}"); a.js(V+".find(e=>e.innerText==='EN').click()"); time.sleep(1)
bring(a,"button[aria-label='查看 "+sys.argv[1]+" 详情']"); before=state(); log('A before',before)
slow=lambda v: open('C:/Y12R/delay.txt','w').write(str(v))
def go(label): bring(a,f"button[aria-label='{label}']"); a.point(*center(a,f"{M}.querySelector(\"button[aria-label='{label}']\")"))
a.js(f"{M}.scrollTop=0"); a.frame(); slow(2.5)
go('查看 '+sys.argv[1]+' 详情')
for _ in range(3): time.sleep(.5); log('B slow',state())
a.shot('slow-b'); a.back(); time.sleep(.7); log('back early',state())
go('查看 '+sys.argv[1]+' 详情'); time.sleep(8); log('B later',state()); a.back(); time.sleep(.6); log('A again',state())
time.sleep(6); log('A settled',state()); a.shot('back-a')
slow(0)
