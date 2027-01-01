import sys, time, json; sys.path.insert(0,r'C:\Y11\rv')
from d import *
T0=time.time(); log=lambda *x: print(round(time.time()-T0,1),*x,flush=True)
M="document.querySelector('main:not([hidden])')"; n=f"{M}.querySelectorAll('li').length"
a=App()
a.tap('首页'); a.tap('发现'); a.tap('分类')
if a.js(f"{M}.innerText.includes('清除条件')"): a.tap('清除条件')
a.until(f"{n}>5"); log('start', a.chips(), a.js(f"{M}.querySelector('.count-badge').innerText"))
# page 2 and a scroll position
a.tap('加载更多') if a.js(f"!!{M}.querySelector('.more')") else None
a.tap('平台，当前为'); a.tap('清空选择'); a.back(); a.text('未选择平台，请'); log('empty', a.rows())
a.tap('清除条件'); a.until(f"{n}>5"); log('reset', a.chips())
a.tap('平台，当前为'); a.tap('全部平台'); a.back()
a.tap('排序，当前为'); a.tap('星标从多到少'); a.until(f"{n}>=20"); a.tap('加载更多'); a.until(f"{n}>20"); time.sleep(.5)
log('catalog two pages', a.js(n), 'scroll', a.scroll(2600)); a.tap('首页') if False else None
a.scroll(1500); before=(a.js(n),a.scroll(),a.chips())
a.tap('搜索应用'); time.sleep(.8); log('ime', a.js('innerHeight'), sh('dumpsys input_method | grep -m1 mInputShown')); a.shot('search-empty')
a.tap('分类，当前为'); a.tap('网络应用'); log('search category', a.chips()); a.tap('清除条件'); log('search reset', a.chips()); a.js("document.querySelector('input[type=search]').focus()"); time.sleep(.3)
a.tap('平台，当前为'); a.tap('全部平台'); a.back(); a.tap('搜索应用') if False else None; x,y=a.js("(()=>{const r=document.querySelector('input[type=search]').getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]})()"); a.point(x,y); time.sleep(.5)
sh('input text yt-dlp'); time.sleep(1.2); log('query', a.js("document.querySelector('input[type=search]').value"), a.rows())
sh('input keyevent 66'); time.sleep(.5); log('history', a.invoke('search_history',change=None))
a.tap('在线搜索'); a.until("!!document.querySelector('.online-results h3 .count-badge') && !document.querySelector('.online-results .icon-spin')",60); time.sleep(2)
log('online', a.js("document.querySelector('.online-results').innerText.slice(0,700)")); a.shot('online')
c=a.js("[...document.querySelectorAll('.online-results li button')].map(e=>e.getAttribute('aria-label'))"); log(len(c))
if c:
    more=a.js("[...document.querySelectorAll('.online-results>button')].map(e=>e.innerText)"); log('more', more)
    if more: a.tap('加载更多在线结果'); a.until(f"document.querySelectorAll('.online-results li').length>{len(c)}||!!document.querySelector('.online-results .notice')",60); time.sleep(1)
    k=a.js("document.querySelectorAll('.online-results li').length"); log('after page 2', k, 'unique', a.js("new Set([...document.querySelectorAll('.online-results li button')].map(e=>e.getAttribute('aria-describedby'))).size"))
    a.scroll(900); pos=a.scroll(); vis=a.js("""(()=>{const e=[...document.querySelectorAll('.online-results li button')].find(e=>{const r=e.getBoundingClientRect();return r.top>200&&r.bottom<700});return e.getAttribute('aria-label')})()""")
    a.tap(vis); a.text('收录状态',30); log('detail', vis, a.js(f"{M}.innerText.slice(0,500)")); a.shot('online-detail')
    a.tap('收藏') if a.js("[...document.querySelectorAll('button')].some(e=>(e.getAttribute('aria-label')||e.innerText).trim()==='收藏')") else None
    time.sleep(.5); a.back(); time.sleep(1); log('back to results', a.js("document.querySelectorAll('.online-results li').length"), pos, a.scroll())
a.tap('退出搜索'); a.until(f"{n}>20"); time.sleep(.5); a.shot('closed-deep'); log('closed', before, (a.js(n),a.scroll(),a.chips()))
a.scroll(0); a.tap('趋势'); a.until(f"{n}>0",60); a.tap('最新'); a.until(f"{n}>0"); log('latest', a.chips(), len(a.rows())); a.tap('分类'); a.until(f"{n}>20"); time.sleep(.4); log('same again', (a.js(n),a.scroll(),a.chips()))
