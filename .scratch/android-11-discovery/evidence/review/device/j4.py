# offline reopen with caches, then narrow English dark
import sys, time, json; sys.path.insert(0,r'C:\Y11\rv')
from d import *
tag=sys.argv[1]; T0=time.time(); log=lambda *x: print(round(time.time()-T0,1),*x,flush=True)
M="document.querySelector('main:not([hidden])')"; n=f"{M}.querySelectorAll('li').length"
idle=f"!{M}.querySelector('.icon-spin')"
sh('am force-stop '+PKG); a=App(); log('pid',a.pid,'net',sh("dumpsys connectivity | grep -i 'Active default'"))
c=a.invoke('get_startup_snapshot')['capabilities']; log('caps', {k:c[k] for k in('platform','install','query','uninstall','apk_download')})
a.tap('发现'); a.until(f"{n}>5")
a.tap('趋势'); a.until(f"{idle}&&{n}+!!{M}.querySelector('.notice')>0",60); log('offline board', a.chips(), a.js(f"[...{M}.querySelectorAll('.notice')].map(e=>e.innerText)"), a.rows()[:4]); a.shot(tag+'-offline-board')
a.tap('平台，当前为'); a.tap('全部平台'); a.back(); time.sleep(.5); log('all platforms', len(a.rows())); a.tap('刷新榜单'); time.sleep(1); a.until(idle,60); log('refresh failed keeps', len(a.rows()), a.js(f"[...{M}.querySelectorAll('.notice')].map(e=>e.innerText)"))
a.tap('搜索应用'); time.sleep(.6); log('history', a.js("[...document.querySelectorAll('.search-history li')].map(e=>e.innerText)")); a.shot(tag+'-history')
a.tap('yt-dlp'); time.sleep(1); a.tap('在线搜索'); a.until("!!document.querySelector('.online-results li')&&!document.querySelector('.online-results .icon-spin')",60); time.sleep(.5)
log('offline search', a.js("document.querySelector('.online-results .notice')?.innerText"), a.js("document.querySelectorAll('.online-results li').length")); a.shot(tag+'-offline-search')
v=a.js("document.querySelector('.online-results li button').getAttribute('aria-label')"); a.tap(v); a.text('收录状态',30); time.sleep(1); log('detail', a.js(f"[...{M}.querySelectorAll('button')].map(e=>(e.getAttribute('aria-label')||e.innerText).trim())")); a.shot(tag+'-detail'); a.back()
if tag=='install':
    a.tap('清空关键词'); time.sleep(.5); a.tap('清空全部'); time.sleep(.6); sh('am force-stop '+PKG); a=App(); log('history after clear and restart', a.invoke('search_history',change=None))
else: a.back()
a.invoke('save_appearance',key='language',value='en-US'); a.invoke('save_appearance',key='theme',value='dark'); a.invoke('save_appearance',key='font_size',value='16'); a.invoke('save_appearance',key='ui_scale',value='150')
sh('wm size 840x1745'); sh('am force-stop '+PKG); a=App(); time.sleep(1); log('viewport', a.js('[innerWidth,innerHeight]'))
a.tap('Discover'); a.until(f"{n}>5"); a.shot(tag+'-narrow-catalog')
a.tap('Trending'); a.until(f"{idle}&&{n}+!!{M}.querySelector('.notice')>0",60); a.scroll(0); a.shot(tag+'-narrow-trends'); a.tap('Board, currently'); time.sleep(.6); a.shot(tag+'-narrow-boards'); a.back(); log('overflow', a.overflow())
sh('wm size reset')
for k,v in dict(language='zh-CN',theme='system',font_size='14',ui_scale='100').items(): a.invoke('save_appearance',key=k,value=v)
