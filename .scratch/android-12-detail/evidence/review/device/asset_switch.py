from h import *
a=App(); a.until("!!document.querySelector('.detail-page')"); a.js(f"{M}.scrollTop=0"); a.until("!!document.querySelector('.apk-options li')"); a.frame(); bring(a,'.apk-picker','start')
rows=lambda: a.js(f"[...{M}.querySelectorAll('.apk-options li')].map(e=>e.innerText.replace(/\\n/g,'|'))")
log(rows(),a.js(f"[...{M}.querySelectorAll('.apk-options button,.apk-options input')].map(e=>[e.tagName,e.ariaLabel,e.innerText,e.disabled])"))
x=a.js(f"(()=>{{const e=[...{M}.querySelectorAll('.apk-options button,.apk-options input')].at(-1);e.scrollIntoView({{block:'center'}});const r=e.getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]}})()"); time.sleep(.4); x=center(a,f"[...{M}.querySelectorAll('.apk-options button,.apk-options input')].at(-1)"); a.point(*x); time.sleep(.6)
log('after',rows()); log([b for b in a.js(f"[...{M}.querySelectorAll('button')].map(e=>(e.ariaLabel||e.innerText)+(e.disabled?' (disabled)':''))")][:14]); a.shot('apk-switched')
