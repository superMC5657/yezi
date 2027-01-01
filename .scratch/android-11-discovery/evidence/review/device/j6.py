# 13 hours later: old pages and cards stay visible offline, then get checked online. mode: offline | online
import sys, time, json; sys.path.insert(0,r'C:\Y11\rv')
from d import *
mode=sys.argv[1]; M="document.querySelector('main:not([hidden])')"; idle=f"!{M}.querySelector('.icon-spin')"
note=f"[...{M}.querySelectorAll('.notice')].map(e=>e.innerText)"
sh('am force-stop '+PKG); a=App(); print(sh('date'), sh("dumpsys connectivity | grep -i 'Active default'"))
a.tap('发现'); a.until(f"{M}.querySelectorAll('li').length>5"); a.tap('平台，当前为'); a.tap('全部平台'); a.back()
if mode=='offline':
    a.tap('搜索应用'); time.sleep(.5); a.tap('yt-dlp'); time.sleep(1); a.tap('在线搜索')
    a.until("!!document.querySelector('.online-results .notice')&&!document.querySelector('.online-results .icon-spin')",60)
    print('search', a.js("document.querySelector('.online-results .notice').innerText"), a.js("document.querySelectorAll('.online-results li').length")); a.js("document.querySelector('.online-results').scrollIntoView()"); a.shot('later-search'); a.back(); a.back() if a.js("!!document.querySelector('input[type=search]')") else None
a.spy(); a.tap('趋势'); a.until(f"{idle}&&{M}.querySelectorAll('li').length>0",90); time.sleep(2 if mode=='offline' else 15)
lines=a.js(f"[...{M}.querySelectorAll('li')].map(e=>e.innerText.replace(/\\n/g,' | '))")
print('board', a.js(note), len(lines), 'not updated', sum('未更新' in x for x in lines), a.calls()); print('\n'.join(lines[:6])); a.shot('later-board-'+mode)
r=a.invoke('trend_board',board='weekly',language=None,force=False); print('expired', sum(i['card_expired'] for i in r['items']), 'missing', sum(i['needs_card'] for i in r['items']))
