import sys; sys.path.insert(0,r'.')
from d import *
sh('am force-stop '+PKG); a=App(); M="document.querySelector('main:not([hidden])')"; print(sh('date'), sh("dumpsys connectivity | grep -i 'Active default'"))
a.tap('发现'); a.until(f"{M}.querySelectorAll('li').length>5"); a.tap('平台，当前为'); a.tap('全部平台'); a.back(); a.tap('搜索应用'); time.sleep(.5); a.tap('yt-dlp'); time.sleep(1); a.tap('在线搜索')
a.until("!!document.querySelector('.online-results .notice')&&!document.querySelector('.online-results .icon-spin')",60); print(a.js("document.querySelector('.online-results .notice').innerText"), a.js("document.querySelectorAll('.online-results li').length")); a.js("document.querySelector('.online-results').scrollIntoView()"); a.shot('stale-online')
