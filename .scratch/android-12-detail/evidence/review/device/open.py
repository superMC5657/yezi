# opens one project through the local search; "recent" clears the recent list and opens the project again
from h import *
a=App(); a.until("document.body?.innerText.includes('首页')||!!document.querySelector('.detail-page')",40)
while a.js("!!document.querySelector('.image-preview,.detail-page')"): a.back(); time.sleep(.4)
rec=lambda: a.js(f"(()=>{{const s=[...document.querySelectorAll('main:not([hidden]) section')].find(e=>e.innerText.startsWith('继续查看'));return s?[...s.querySelectorAll('.app-name')].map(e=>e.innerText):null}})()")
if len(sys.argv)>2:
    a.tap('首页'); time.sleep(1); log('recent',rec()); a.tap('清空浏览记录'); time.sleep(1.5); log('cleared',rec()); a.shot('recent-cleared')
find(a,sys.argv[1],sys.argv[1]); a.until(f"!!{M}.querySelector('.readme-page .readme-markdown-body')",60); log('open',a.js(f"{M}.innerText.slice(0,120)").replace('\n',' | '))
if len(sys.argv)>2:
    while a.js("!!document.querySelector('.detail-page')"): a.back(); time.sleep(.4)
    a.tap('首页'); time.sleep(1); log('opened again',rec()); a.shot('recent-again')
