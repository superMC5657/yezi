# how soon the stored page is back after returning from another project on a slow line
from h import *
slow=lambda v: open('C:/Y12R/delay.txt','w').write(str(v)); slow(0)
a=App(); a.until("document.body?.innerText.includes('首页')",40); time.sleep(1)
while a.js("!!document.querySelector('.detail-page')"): a.back(); time.sleep(.4)
find(a,'Gopeed','Gopeed'); B=f"!!{M}.querySelector('.readme-page .readme-markdown-body')"; a.until(B,60); time.sleep(4); a.frame()
for n in range(3):
    bring(a,"button[aria-label='查看 yt-dlp 详情']"); slow(2.5); a.point(*center(a,f"{M}.querySelector(\"button[aria-label='查看 yt-dlp 详情']\")")); a.until(f"{M}.querySelector('h1,h2')?.innerText.includes('yt-dlp')",20); time.sleep(1.2)
    a.js("""window.__t=null;window.__m=[];addEventListener('popstate',()=>{const s=performance.now();const q=x=>document.querySelector("main:not([hidden])").querySelector(x);const seen={};const f=()=>{for(const [k,x] of [['apk','.apk-options li'],['similar',"button[aria-label='查看 yt-dlp 详情']"],['readme','.readme-markdown-body']])if(!seen[k]&&q(x)){seen[k]=Math.round(performance.now()-s)}window.__t=seen;if(Object.keys(seen).length<3&&performance.now()-s<15000)setTimeout(f,20)};f()},{once:true})""")
    sh('input keyevent 4'); time.sleep(7); log(n,a.js('window.__t')); slow(0); time.sleep(3)
