from h import *
sh('svc wifi disable; svc data disable'); time.sleep(1); sh('am force-stop '+PKG); a=App(); a.until("document.body?.innerText.includes('继续查看')",40); time.sleep(1.5)
a.tap('查看 Gopeed 详情'); a.until(f"!!{M}.querySelector('.readme-page')",20)
q=lambda: a.js(f"[...{M}.querySelectorAll('li .app-card')].map(e=>[e.querySelector('.app-name').innerText,!!e.querySelector('img')?.naturalWidth])")
time.sleep(3); log('at the top',q()); bring(a,"button[aria-label='查看 qBittorrent 详情']"); time.sleep(2); log('in view',q()); a.shot('offline-similar')
sh('svc wifi enable; svc data enable'); time.sleep(4)
