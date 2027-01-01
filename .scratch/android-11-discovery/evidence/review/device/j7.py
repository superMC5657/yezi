# page rebuild, account change, background and foreground
import sys, time, json; sys.path.insert(0,r'C:\Y11\rv')
from d import *
M="document.querySelector('main:not([hidden])')"; idle=f"!{M}.querySelector('.icon-spin')"
ON="document.querySelectorAll('.online-results li').length"
a=App(); a.tap('首页') if a.js("!!document.querySelector('nav')") else None; a.tap('发现')
if not a.js("!!document.querySelector('input[type=search]')"): a.tap('搜索应用'); time.sleep(.5)
x,y=a.js("(()=>{const r=document.querySelector('input[type=search]').getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]})()"); a.point(x,y)
if a.js("!document.querySelector('input[type=search]').value"): sh('input text yt-dlp'); time.sleep(1.2)
a.until(f"!!{M}.querySelector('.online-results')")
if not a.js(ON): a.tap('在线搜索'); a.until(ON+'>0',60)
k=a.js(ON); time.sleep(1); a.spy()
a.js('setTimeout(()=>location.reload(),50),1'); time.sleep(2); a.until(ON+'>0',30); time.sleep(1)
print('rebuilt', k, a.js(ON), a.calls())
a.js("window.dispatchEvent(new Event('yezi://account-changed'))"); time.sleep(1.5); print('same account read again', a.js(ON), a.calls())
g=a.invoke('mobile_account',request={'action':'read'})['generation']
r=a.invoke('mobile_account',request={'action':'logout','generation':g}); print('signed out', g, '->', r['generation'], r['status'])
a.js("window.dispatchEvent(new Event('yezi://account-changed'))"); time.sleep(2); print('account changed', a.js(ON), a.calls()); a.shot('after-account-change')
a.back(); a.back() if a.js("!!document.querySelector('input[type=search]')") else None
a.tap('趋势'); a.until(f"{idle}&&{M}.querySelectorAll('li').length>0",90); time.sleep(3); print('board opened', a.calls())
sh('input keyevent 3'); time.sleep(2); sh(f'am start -n {PKG}/com.yezi.mobile.MainActivity'); time.sleep(2.5)
print('foreground', a.calls(), len(a.rows()), 'spinner', a.js(f"!{idle}"))
a.tap('最新'); a.tap('趋势'); time.sleep(1.5); print('view again', a.calls(), len(a.rows()))
a.tap('刷新榜单'); time.sleep(1); a.until(idle,90); time.sleep(8); print('refresh', a.calls(), a.js(f"[...{M}.querySelectorAll('.notice')].map(e=>e.innerText)")); a.shot('refreshed')
a.tap('我的'); time.sleep(1); print('favorites', a.js(f"[...{M}.querySelectorAll('li .app-card')].map(e=>e.innerText.replace(/\\n/g,' | '))")); a.shot('favorites')
