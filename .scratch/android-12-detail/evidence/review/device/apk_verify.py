from h import *
slow=lambda v: open('C:/Y12R/delay.txt','w').write(str(v)); slow(0)
a=App(); a.until("!!document.querySelector('.detail-page')"); a.js(f"{M}.scrollTop=0"); a.tap('下载并核验'); time.sleep(1); log(a.js(f"{M}.innerText").split('发布说明')[0][-260:].replace('\n',' | '))
a.until(f"/安装应用|开始安装|安装/.test([...{M}.querySelectorAll('button')].map(e=>e.innerText).join())&&!{M}.innerText.includes('正在下载')",60); time.sleep(1.5)
log([b for b in a.js(f"[...{M}.querySelectorAll('button')].map(e=>e.innerText)")][:12]); log(a.invoke('apk_downloads')['tasks']); a.shot('apk-verified')
