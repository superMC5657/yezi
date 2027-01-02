# clean session: pinch evidence, then recent views, recreation and restart
from h import *
adb('logcat','-c'); sh('am force-stop '+PKG); a=App(); log('home',a.until("document.body?.innerText.includes('首页')",40)); time.sleep(2)
rec=lambda: a.js(f"(()=>{{const s=[...document.querySelectorAll('main:not([hidden]) section')].find(e=>e.innerText.startsWith('继续查看'));return s&&[...s.querySelectorAll('.app-name')].map(e=>e.innerText)}})()")
log('recent',rec()); a.shot('home-recent')
find(a,'LocalSend','LocalSend'); IMG="[...document.querySelectorAll('.readme-page img.readme-zoomable')].filter(i=>i.naturalWidth>200)"
a.until(f"{IMG}.length>0",40); a.js(f"{IMG}[0].scrollIntoView({{block:'center'}})"); time.sleep(.8)
a.point(*center(a,IMG+'[0]')); a.until("!!document.querySelector('.image-preview')"); time.sleep(.5); a.shot('image')
tr=lambda: a.js("document.querySelector('.image-preview img').style.transform")
def two(a0,b0,a1,b1,n=4,p=[60]):
    e2=lambda e:';'.join(f'sendevent /dev/input/event2 {t} {c} {v}' for t,c,v in e)
    def s(i,x,y,id=None): p[0]+=1; return [(3,47,i)]+([(3,57,id)] if id else [])+[(3,53,int(x)),(3,54,int(y)),(3,58,p[0])]
    c=[e2(s(0,*a0,p[0]+900)+s(1,*b0,p[0]+901)+[(1,330,1),(0,0,0)])]
    for k in range(1,n+1): c.append(e2(s(0,*[u+(v-u)*k/n for u,v in zip(a0,a1)])+s(1,*[u+(v-u)*k/n for u,v in zip(b0,b1)])+[(0,0,0)]))
    c.append(e2([(3,47,0),(3,57,-1),(3,47,1),(3,57,-1),(1,330,0),(0,0,0)])); sh("su 0 sh -c '"+';sleep 0.02;'.join(c)+"'"); time.sleep(.4)
for _ in range(2):
    two((14000,16000),(18000,16000),(10500,16000),(21500,16000)); log('out',tr())
a.shot('image-pinched'); two((10500,16000),(21500,16000),(14500,16000),(17500,16000)); log('in',tr())
log('page zoom',a.js('visualViewport.scale')); a.back(); log('closed',a.js("!document.querySelector('.image-preview')"))
