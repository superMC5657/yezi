# offline after a process restart: cached detail, README, pictures, icons and similar projects
from h import *
sh('svc wifi disable; svc data disable'); time.sleep(1); sh('am force-stop '+PKG); a=App(); a.until("document.body?.innerText.includes('继续查看')",40); time.sleep(1.5)
log('recent',a.js("[...[...document.querySelectorAll('main:not([hidden]) section')].find(e=>e.innerText.startsWith('继续查看')).querySelectorAll('li')].map(e=>[e.querySelector('.app-name').innerText,!!e.querySelector('img')?.naturalWidth])")); a.shot('offline-home')
a.tap('查看 Gopeed 详情'); a.until(f"!!{M}.querySelector('.readme-page .readme-markdown-body')",20); time.sleep(2)
log(a.js(f"{M}.innerText.slice(0,420)").replace('\n',' | ')); a.shot('offline-detail')
log('notices',a.js(f"[...{M}.querySelectorAll('.notice')].map(e=>e.innerText)")); bring(a,'.readme-heading','start'); time.sleep(.6); a.shot('offline-readme')
log('images',a.js(f"[...{M}.querySelectorAll('.readme-page img')].map(i=>[i.alt.slice(0,16),i.naturalWidth]).slice(0,12)"))
time.sleep(4); log('similar',a.js(f"[...{M}.querySelectorAll('li .app-card')].map(e=>[e.querySelector('.app-name').innerText,!!e.querySelector('img')?.naturalWidth])"))
a.tap('EN'); time.sleep(5); log('en',repr(a.js(f"{M}.querySelector('.readme-page .readme-markdown-body').innerText.slice(0,90)")),a.js(f"[...{M}.querySelectorAll('.readme-page .caption,.readme-page .notice')].map(e=>e.innerText)"))
sh('svc wifi enable; svc data enable'); time.sleep(4); log('online again',a.js(f"[...{M}.querySelectorAll('.notice')].map(e=>e.innerText)"))
