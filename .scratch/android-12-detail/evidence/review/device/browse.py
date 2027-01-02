# browse edition: reading and export work, nothing can verify or install
from h import *
a=App(); a.until("document.body?.innerText.includes('首页')",40); time.sleep(1); log('platform',a.invoke('platform_info') if len(sys.argv)>1 else '')
sys.argv[1:] or find(a,'LocalSend','LocalSend'); a.until(f"!!{M}.querySelector('.release-files')",30); a.until(f"!!{M}.querySelector('.readme-page .readme-markdown-body')",30); time.sleep(.5)
log('actions',[b for b in a.js(f"[...{M}.querySelectorAll('button')].map(e=>e.innerText.replace(/\\n/g,' '))")][:10]); a.shot('browse-detail')
a.js("document.querySelector('.release-files button').scrollIntoView({block:'start'})"); time.sleep(.3)
if a.js("document.querySelector('.release-files button').ariaExpanded")!='true': a.point(*center(a,"document.querySelector('.release-files button')")); time.sleep(.5)
log(a.js("[...document.querySelectorAll('.release-files .caption')].map(e=>e.innerText)"),a.js("[...document.querySelectorAll('.file-actions button')].filter(e=>!e.disabled).length")); a.shot('browse-files')
for c,k in (('apk_installs',{}),('start_apk_download',{'appId':'localsend/localsend','selectionKey':'x','attemptId':'0'*32})):
    try: log(c,a.invoke(c,**k))
    except Exception as e: log(c,'rejected',re.findall(r"'(?:description|value)': '([^']*)'",str(e))[:1])
