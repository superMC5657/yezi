from h import *; import u
a=App()
if a.js("!document.querySelector('.detail-page')"): find(a,'LocalSend','LocalSend')
IMG="[...document.querySelectorAll('.readme-page img.readme-zoomable')].filter(i=>i.naturalWidth>200)"
a.until(f"{IMG}.length>0",60); time.sleep(1)
a.js(f"{IMG}[0].scrollIntoView({{block:'center'}})"); time.sleep(1); before=a.scroll()
a.point(*center(a,IMG+'[0]')); a.until("!!document.querySelector('.image-preview')"); time.sleep(.6); a.shot('image'); log('open',a.js("document.querySelector('.image-preview .modal-title').innerText"))
tr=lambda: a.js("document.querySelector('.image-preview img').style.transform")
cx,cy=center(a,"document.querySelector('.readme-image-stage')")
# two fingers through the kernel touch device, so Android delivers a real multi-touch gesture
dev=[l for l in sh("getevent -pl 2>/dev/null").split('add device') if 'ABS_MT_SLOT' in l]; path=dev[0].split('\n')[0].split(': ')[1]; mx=int(re.search(r'ABS_MT_POSITION_X.*?max (\d+)',dev[0])[1]); my=int(re.search(r'ABS_MT_POSITION_Y.*?max (\d+)',dev[0])[1]); log(path,mx,my)
r,ox,oy=a.frame(); X=lambda x:int((x*r+ox)*mx/1080); Y=lambda y:int((y*r+oy)*my/2400)
import itertools,random; PR=itertools.count(random.randint(60,600))
def ev(*rows): return ';'.join(f'sendevent {path} {t} {c} {v}' for t,c,v in rows)
def slot(i,x,y,down=None):
    rows=[(3,47,i)]
    if down is not None: rows.append((3,57,down))
    if down!=4294967295: rows+=[(3,53,X(x)),(3,54,Y(y)),(3,58,next(PR))]
    return rows
cmds=[ev(*slot(0,cx-40,cy,11),*slot(1,cx+40,cy,12),(1,330,1),(0,0,0))]
for s in range(1,9): cmds.append(ev(*slot(0,cx-40-s*8,cy),*slot(1,cx+40+s*8,cy),(0,0,0)))
cmds.append(ev((3,47,0),(3,57,-1),(3,47,1),(3,57,-1),(1,330,0),(0,0,0)))
sh("su 0 sh -c '"+';sleep 0.02;'.join(cmds)+"'"); time.sleep(.5); z=tr(); log('pinch',z); a.shot('image-pinched')
px,py=int(cx*r+ox),int(cy*r+oy); sh(f'input swipe {px} {py} {px+150} {py+60} 300'); time.sleep(.4); log('pan',tr())
a.tap('下一张'); log('next',a.js("document.querySelector('.image-preview .modal-title').innerText"),tr()); a.shot('image-next')
a.tap('放大'); log('zoom button',tr()); a.tap('重置缩放'); log('reset',tr())
sh(f'input tap {px} {py}; input tap {px} {py}'); time.sleep(.5); log('double tap',tr()); sh(f'input tap {px} {py}; input tap {px} {py}'); time.sleep(.5); log('again',tr())
a.tap('复制图片'); time.sleep(1.2); log('copy',a.js("[...document.querySelectorAll('.readme-preview-tools button')].at(-1).ariaLabel")); a.shot('image-copied')
log('stored',sh(f"run-as {PKG} ls -lR cache files | grep -i -B2 -A2 clipboard"))
a.back(); time.sleep(.6); log('closed',a.js("!document.querySelector('.image-preview')"),before,a.scroll())
# code, chapters, links
a.js("document.querySelector('.readme-code-head button').scrollIntoView({block:'center'})"); time.sleep(.5); want=a.js("document.querySelector('.readme-code-head').nextElementSibling.querySelector('code').textContent"); a.point(*center(a,"document.querySelector('.readme-code-head button')")); time.sleep(.8); log('code copied',a.js("document.querySelector('.readme-code-head button').ariaLabel"),repr(want[:60])); a.shot('code-copied')
log('wide',a.js("[...document.querySelectorAll('.readme-page pre,.readme-page table')].map(e=>[e.tagName,e.scrollWidth,e.clientWidth])"),'page overflow',a.overflow())
a.tap('章节导航'); time.sleep(.3); a.shot('outline'); y=a.js("(()=>{const b=[...document.querySelectorAll('.readme-outline button')].find(e=>e.innerText==='Troubleshooting');b.click();return 1})()"); time.sleep(1.2); log('chapter top',a.js("[...document.querySelectorAll('.readme-page h2')].find(e=>e.innerText==='Troubleshooting').getBoundingClientRect().top"))
a.js("[...document.querySelectorAll('.readme-page a')].find(e=>e.innerText==='中文').scrollIntoView({block:'center'})"); time.sleep(.5); a.point(*center(a,"[...document.querySelectorAll('.readme-page a')].find(e=>e.innerText==='中文')")); time.sleep(3); log('link ->',sh("dumpsys activity activities | grep -m1 -i ResumedActivity")); log(sh("dumpsys activity activities | grep -m1 'dat=https'"))
