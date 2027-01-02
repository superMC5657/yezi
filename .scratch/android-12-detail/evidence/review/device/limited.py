# the anonymous quota is used up: what the detail page and the README say
from h import *
a=App(); a.until("document.body?.innerText.includes('首页')||!!document.querySelector('.detail-page')",40); time.sleep(1)
while a.js("!!document.querySelector('.detail-page')"): a.back(); time.sleep(.4)
find(a,sys.argv[1],sys.argv[1]); 
note=lambda: a.js(f"[...{M}.querySelectorAll('.notice')].map(e=>e.innerText.replace(/\\n+/g,' | '))")
a.until(f"!{M}.innerText.includes('正在读取发布信息')&&!{M}.innerText.includes('正在加载完整文档')",60); log('open',note()); a.tap('刷新详情'); time.sleep(1); a.until(f"!{M}.innerText.includes('正在读取发布信息')",60); time.sleep(1); log('refreshed',note(),a.js(f"{M}.innerText.slice(0,160)").replace('\n',' | ')); a.shot('limited-'+sys.argv[1].lower())
