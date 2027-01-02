# the picker may hand over a document the user already has; and a save may be stopped while the picker is open
from h import *; import u
NAME='LocalSend-CLI-1.19.1-macos-arm-64.tar.gz'; OWN='/sdcard/Download/my-backup.bin'
a=App()
if a.js("!document.querySelector('.detail-page')||!document.querySelector('.detail-page').innerText.includes('LocalSend')"): find(a,'LocalSend','LocalSend')
a.until(f"!!{M}.querySelector('.release-files')",60)
if a.js("document.querySelector('.release-files button').ariaExpanded")!='true': a.js("document.querySelector('.release-files button').click()"); time.sleep(.5)
a.until("!document.querySelector('.file-actions button')?.disabled",60)
row=f"[...document.querySelectorAll('.release-file-list li')].find(e=>e.firstChild.innerText==={json.dumps(NAME)})"
st=lambda: a.js(f"{row}?.querySelector('.file-task')?.innerText.replace(/\\n+/g,' | ')")
def btn(text):
    a.js(f"{row}.scrollIntoView({{block:'center'}})"); time.sleep(.4)
    a.point(*a.until(f"(()=>{{const b=[...{row}.querySelectorAll('button')].find(e=>e.innerText.trim().startsWith({json.dumps(text)})&&!e.disabled);if(!b)return null;const r=b.getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]}})()",20)); time.sleep(.6)
def downloads(): u.press(content_desc='Show roots'); u.press(text='Downloads'); time.sleep(.8)
own=lambda: sh(f"ls -l /sdcard/Download; sha256sum '{OWN}'")
sh(f"rm -f /sdcard/Download/*; echo 'notes of the user' > '{OWN}'; content call --uri content://media --method scan_volume --arg external_primary"); time.sleep(2); before=own(); log('before',before)
if '尚未保存' not in (st() or ''): btn('重' if st() else '仅下载')
a.until(f"{row}.innerText.includes('尚未保存')",90); log('ready',st())
btn('保存到…'); u.wait(resource_id='android:id/button1'); downloads()
n=u.wait(resource_id='android:id/title',text='my-backup'); log('tapped',n); sh(f'input tap {n[0]} {n[1]}'); time.sleep(1); a.shot('occupied-tapped'); log('name',(u.node(resource_id='android:id/title') or '') and [x for x in re.findall(r'text="([^"]*)"',u.dump()) if x])
u.press(resource_id='android:id/button1'); time.sleep(.8); a.shot('occupied-picker')
if (q:=u.node(resource_id='android:id/message')): log('system asks',q[2]['text']); u.press(resource_id='android:id/button1')
time.sleep(1.5); a.until(f"!{row}.innerText.includes('正在保存')",20); log('occupied',st()); a.shot('export-occupied')
after=own(); log('unchanged',after==before,after); assert after==before
btn('保存到…'); u.wait(resource_id='android:id/button1'); downloads()
task=next(t for t in a.invoke('file_exports')['tasks'] if t['file_name']==NAME); log('picking',task['status'])
a.invoke('stop_saving_export',request={'attemptId':task['attempt_id']}); time.sleep(.6); log('stopped with the picker open',st())
u.press(resource_id='android:id/button1'); time.sleep(.8)
if u.node(resource_id='android:id/message'): u.press(resource_id='android:id/button1')
time.sleep(2); log('picked after stopping',st()); a.shot('export-stopped'); log('left behind',own()); assert own()==before
btn('丢弃'); time.sleep(.8); log('private',sh(f'run-as {PKG} ls -lR files/yezi/file-exports')); sh(f"rm '{OWN}'"); log('removed',sh('ls /sdcard/Download'))
