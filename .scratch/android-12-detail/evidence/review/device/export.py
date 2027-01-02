import sys; from h import *; import u
NAME=sys.argv[1] if len(sys.argv)>1 else 'LocalSend-CLI-1.19.1-macos-arm-64.tar.gz'
a=App()
if a.js("!document.querySelector('.detail-page')"): find(a,'LocalSend','LocalSend')
a.until(f"!!{M}.querySelector('.release-files')",60)
if a.js("document.querySelector('.release-files button').ariaExpanded")!='true': a.js("document.querySelector('.release-files button').click()"); time.sleep(.5)
a.until("!document.querySelector('.file-actions button')?.disabled",60)
row=f"[...document.querySelectorAll('.release-file-list li')].find(e=>e.firstChild.innerText==={json.dumps(NAME)})"
st=lambda: a.js(f"{row}?.querySelector('.file-task')?.innerText.replace(/\\n+/g,' | ')")
def btn(text):
    a.js(f"{row}.scrollIntoView({{block:'center'}})"); time.sleep(.4)
    x,y=a.until(f"(()=>{{const b=[...{row}.querySelectorAll('button')].find(e=>e.innerText.trim()==={json.dumps(text)}&&!e.disabled);if(!b)return null;const r=b.getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]}})()",20); a.point(x,y); time.sleep(.6)
def root(title):
    u.press(content_desc='Show roots'); u.press(text=title); time.sleep(.8)
if not st(): btn('仅下载')
elif '重' in st(): btn('重新下载文件' if '重新下载文件' in st() else '重试')
log(st()); a.until(f"{row}.innerText.includes('尚未保存')",90); log('ready',st()); a.shot('export-ready')
btn('保存到…'); u.wait(resource_id='android:id/button1'); a.shot('picker'); log('while picking',st())
sh('input keyevent 4'); time.sleep(1);
if u.node(resource_id='android:id/button1'): sh('input keyevent 4'); time.sleep(1)
a.until(f"!{row}.innerText.includes('正在保存')",15); log('picker cancelled:',st()); a.shot('export-cancelled')
for title in ('test-refuse','test-full'):
    btn('保存到…'); u.wait(resource_id='android:id/button1'); root(title); u.press(resource_id='android:id/button1'); time.sleep(1.5)
    a.until(f"!{row}.innerText.includes('正在保存')",20); log(title,':',st()); a.shot('export-'+title)
log('provider',sh("logcat -d -s refusing:I | tail -6"))
btn('保存到…'); u.wait(resource_id='android:id/button1'); root('Downloads'); u.press(resource_id='android:id/button1'); time.sleep(1.5)
a.until(f"{row}.innerText.includes('已保存')",20); log('saved:',st()); a.shot('export-saved')
log('file',sh('ls -l /sdcard/Download; sha256sum /sdcard/Download/'+NAME)); log('private',sh(f'run-as {PKG} ls -lR files/yezi/file-exports'))
log('installs',a.invoke('apk_installs')['installs'],'downloads',a.invoke('apk_downloads')['tasks'])
