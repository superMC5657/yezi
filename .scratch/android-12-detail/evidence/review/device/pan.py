# one finger moves an enlarged picture, switching resets it
from h import *
a=App(); a.until("document.body?.innerText.includes('首页')||!!document.querySelector('.detail-page')",40)
if a.js("!document.querySelector('.detail-page')"): find(a,'LocalSend','LocalSend')
IMG="[...document.querySelectorAll('.readme-page img.readme-zoomable')].filter(i=>i.naturalWidth>200)"
a.until(f"{IMG}.length>0",60); a.js(f"{IMG}[0].scrollIntoView({{block:'center'}})"); time.sleep(1)
a.point(*center(a,IMG+'[0]')); a.until("!!document.querySelector('.image-preview')"); time.sleep(.6)
tr=lambda: a.js("document.querySelector('.image-preview img').style.transform")
x,y=center(a,"document.querySelector('.readme-image-stage')"); r,ox,oy=a.frame(); x,y=int(x*r+ox),int(y*r+oy)
sh(f'input tap {x} {y}; input tap {x} {y}'); time.sleep(.5); log('double tap',tr()); sh(f'input swipe {x} {y} {x+200} {y+60} 400'); time.sleep(.5); log('pan',tr()); a.shot('image-panned')
a.tap('下一张'); log('next',tr()); a.back(); time.sleep(.5); log('closed',a.js("!document.querySelector('.image-preview')"))
