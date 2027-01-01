import sys, time, json; sys.path.insert(0,r'.')
from d import *
T0=time.time(); log=lambda *x: print(round(time.time()-T0,1),*x,flush=True)
a=App(); M="document.querySelector('main:not([hidden])')"
a.js("window.__n={};(()=>{const i=window.__TAURI_INTERNALS__,f=i.invoke;try{i.invoke=(c,...r)=>{__n[c]=(__n[c]||0)+1;return f(c,...r)}}catch(e){__n.err=String(e)}})()")
if a.js(f"!!{M} && {M}.getAttribute('aria-label')")!='发现': a.tap('发现')
a.tap('趋势')
a.until(f"!{M}.querySelector('.icon-spin') && ({M}.querySelectorAll('li').length>0 || !!{M}.querySelector('.notice,.empty'))",90)
if a.js(f"{M}.innerText.includes('当前离线')||!!{M}.querySelector('.notice')"): a.tap('刷新榜单'); time.sleep(1); a.until(f"!{M}.querySelector('.icon-spin')",90)
log('weekly android', a.chips(), a.rows(), a.js(f"{M}.querySelector('.board-time')?.innerText"), a.js(f"[...{M}.querySelectorAll('.notice')].map(e=>e.innerText)"))
a.tap('平台，当前为'); a.tap('全部平台'); a.back(); time.sleep(1)
log('weekly all', len(a.rows()), a.js(f"[...{M}.querySelectorAll('li')].slice(0,4).map(e=>e.innerText.replace(/\\n/g,' | '))")); a.shot('trends-weekly')
for b in ['日趋势','月趋势','新秀','上升最快','健康度']:
    a.tap('榜单，当前为'); a.tap(b); t=time.time(); time.sleep(.5)
    a.until(f"!{M}.querySelector('.icon-spin') && ({M}.querySelectorAll('li').length>0 || !!{M}.querySelector('.notice,.empty'))",90)
    log(b, round(time.time()-t,1),'s', len(a.rows()), a.js(f"[...{M}.querySelectorAll('li')].slice(0,2).map(e=>e.innerText.replace(/\\n/g,' | '))"), a.js(f"[...{M}.querySelectorAll('.notice')].map(e=>e.innerText)"))
    a.shot('trends-'+{'日趋势':'daily','月趋势':'monthly','新秀':'new','上升最快':'rising','健康度':'healthy'}[b])
log('overflow', a.overflow()); log('ipc', a.js('JSON.stringify(__n)'))
