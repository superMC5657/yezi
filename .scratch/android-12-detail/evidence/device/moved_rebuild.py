from h import *
a=App()
while a.js("!!document.querySelector('.image-preview,.detail-page')"): a.back(); time.sleep(.3)
find(a,'FlClash','FlClash'); a.until(f"{M}.innerText.includes('已迁至')",30); log(a.js(f"{M}.querySelector('.release-note').innerText")); a.shot('moved')
a.js("document.querySelector('.release-files button').scrollIntoView({block:'start'})"); time.sleep(.3); a.point(*center(a,"document.querySelector('.release-files button')")); time.sleep(.5); log(a.js("[...document.querySelectorAll('.release-files .caption')].map(e=>e.innerText)"),a.js("[...document.querySelectorAll('.file-actions button')].map(e=>e.disabled)")); a.shot('moved-files')
# recreation with the picture open
IMG=f"[...{M}.querySelectorAll('.readme-page img.readme-zoomable')].filter(i=>i.naturalWidth>200)"; a.until(f"{IMG}.length>0",30)
a.js(f"{IMG}[0].scrollIntoView({{block:'center'}})"); time.sleep(.8); a.point(*center(a,IMG+'[0]')); a.until("!!document.querySelector('.image-preview')"); sc=a.scroll()
sh('settings put system accelerometer_rotation 0; settings put system user_rotation 1'); time.sleep(2.5); a.attach(); log('landscape',a.js("[innerWidth,innerHeight,!!document.querySelector('.image-preview'),document.querySelector('.detail-page h1,.detail-page h2')?.innerText]")); a.shot('landscape-image')
sh('settings put system user_rotation 0'); time.sleep(2); a.attach(); log('portrait',a.js("!!document.querySelector('.image-preview')")); a.back(); time.sleep(.5); log('closed',a.js("!document.querySelector('.image-preview')"),sc,a.scroll())
