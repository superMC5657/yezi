# README retry on a page that reads nothing by itself, the issue link, a project on another host
from h import *
slow=lambda v: open('C:/Y12R/delay.txt','w').write(str(v)); slow(0)
a=App(); a.until("document.body?.innerText.includes('首页')||!!document.querySelector('.detail-page')",40); time.sleep(1)
while a.js("!!document.querySelector('.detail-page')"): a.back(); time.sleep(.4)
find(a,'LocalSend','LocalSend'); time.sleep(2)
if a.js(f"[...{M}.querySelectorAll('button')].some(e=>e.innerText.trim()==='收藏')"): a.tap('收藏'); time.sleep(.6)
while a.js("!!document.querySelector('.detail-page')"): a.back(); time.sleep(.4)
a.tap('我的'); time.sleep(1); a.tap('查看 LocalSend 详情'); a.until(f"!!{M}.querySelector('.readme-page .readme-markdown-body')",30); time.sleep(1)
note=lambda: a.js(f"[...{M}.querySelectorAll('.readme-page .notice,.readme-page > .caption')].map(e=>e.innerText.replace(/\\n+/g,' | '))")
log('opened from mine',note()); slow(-1); a.js(f"{M}.scrollTop=0"); a.tap('刷新详情'); a.until(f"{M}.innerText.includes('未能更新 README')",60); log('failed',note(),a.js(f"[...{M}.querySelectorAll('.notice')].map(e=>e.innerText.replace(/\\n+/g,' | '))"))
bring(a,'.readme-heading'); a.shot('mine-readme-failed'); slow(0); a.tap('重试 README'); a.until(f"!{M}.innerText.includes('未能更新 README')",60); log('after retry',note()); a.shot('mine-readme-retried')
x="[...document.querySelectorAll('.detail-page a,.detail-page button')].find(e=>e.innerText.trim()==='在源码仓提交')"; a.js(x+".scrollIntoView({block:'center'})"); time.sleep(.6); a.shot('feedback'); a.point(*center(a,x)); time.sleep(3)
log('issue ->',sh("dumpsys activity activities | grep -m1 'dat=https'")[:400]); sh('input keyevent 4'); time.sleep(1)
if len(sys.argv)>1:
    a.open(); r=a.js(f"(async()=>{{try{{return await window.__TAURI_INTERNALS__.invoke('readme_page',{{appId:{json.dumps(sys.argv[1])},mode:'normal'}})}}catch(e){{return String(e)}}}})()"); log('other host',r)
    d=a.js(f"(async()=>{{try{{const d=await window.__TAURI_INTERNALS__.invoke('browse_detail',{{appId:{json.dumps(sys.argv[1])},mode:'normal'}});return [d.status,d.version,d.action,d.failure,d.files?.files.length,d.files?.files.filter(f=>f.key).length]}}catch(e){{return String(e)}}}})()"); log('detail',d)
    log('row',a.invoke('app_actions',appIds=[sys.argv[1]]))
