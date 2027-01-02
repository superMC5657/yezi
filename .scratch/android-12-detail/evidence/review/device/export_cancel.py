# verified APK download beside an export that is cancelled mid-way and retried
from h import *
slow=lambda v: open('C:/Y12R/delay.txt','w').write(str(v)); slow(0)
a=App();
if a.js("!document.querySelector('.detail-page')||!document.querySelector('.detail-page').innerText.includes('LocalSend')"): find(a,'LocalSend','LocalSend')
a.until(f"!!{M}.querySelector('.release-files')",40)
NAME='LocalSend-CLI-1.19.1-macos-arm-64.tar.gz'
if a.js("document.querySelector('.release-files button').ariaExpanded")!='true': a.js("document.querySelector('.release-files button').click()"); time.sleep(.4)
row=f"[...document.querySelectorAll('.release-file-list li')].find(e=>e.firstChild.innerText==={json.dumps(NAME)})"
st=lambda: a.js(f"{row}?.querySelector('.file-task')?.innerText.replace(/\\n+/g,' | ')")
def btn(t):
    a.js(f"{row}.scrollIntoView({{block:'center'}})"); time.sleep(.3)
    a.point(*a.until(f"(()=>{{const b=[...{row}.querySelectorAll('button')].find(e=>e.innerText.trim().startsWith({json.dumps(t)})&&!e.disabled);if(!b)return null;const r=b.getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]}})()",20)); time.sleep(.4)
log('start',st()); slow(3); btn('重新下载' if st() else '仅下载'); log('running',st()); a.shot('export-running'); btn('取消下载'); time.sleep(1); log('cancelled',st()); a.shot('export-download-cancelled')
log('private',sh(f'run-as {PKG} ls -R files/yezi/file-exports')); slow(0)
log(a.js(f"[...{row}.querySelectorAll('button')].map(e=>e.innerText)")); btn('重' if st() else '仅下载'); a.until(f"{row}.innerText.includes('尚未保存')",60); log('retried',st()); btn('丢弃'); time.sleep(.8); log('discarded',st(),sh(f'run-as {PKG} ls -R files/yezi/file-exports'))
log('installs',a.invoke('apk_installs')['installs'],'downloads',a.invoke('apk_downloads')['tasks'])
