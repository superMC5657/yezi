import json, os, re, subprocess, time, urllib.request
from websockets.sync.client import connect
ADB=r'E:\envs\android_sdk\platform-tools\adb.exe'; S='emulator-5594'; PKG='com.yezi.mobile.debug'
OUT=os.environ.get('OUT', r'C:\Y11\device'); os.makedirs(OUT, exist_ok=True)
def adb(*a, raw=False):
    r=subprocess.run([ADB,'-s',S,*a],capture_output=True)
    return r.stdout if raw else r.stdout.decode('utf8','replace').strip()
def sh(c): return adb('shell',c)
class App:
    def __init__(s, clear=False):
        if clear: sh('pm clear '+PKG)
        s.open()
    def open(s):
        sh(f'am start -W -n {PKG}/com.yezi.mobile.MainActivity'); s.attach()
    def attach(s):
        for _ in range(40):
            pid=sh('pidof '+PKG)
            if pid:
                adb('forward','tcp:19222','localabstract:webview_devtools_remote_'+pid)
                try:
                    url=[p for p in json.load(urllib.request.build_opener(urllib.request.ProxyHandler({})).open('http://127.0.0.1:19222/json',timeout=3)) if p['type']=='page'][0]['webSocketDebuggerUrl']
                    s.ws=connect(url,max_size=None); s.pid=pid; s.n=0; return
                except Exception as e: err=e
            time.sleep(.5)
        raise RuntimeError(err)
    def js(s, e, wait=True):
        s.n+=1; s.ws.send(json.dumps(dict(id=s.n,method='Runtime.evaluate',params=dict(expression=e,awaitPromise=True,returnByValue=True))))
        while True:
            m=json.loads(s.ws.recv(timeout=90))
            if m.get('id')==s.n:
                r=m['result']
                if 'exceptionDetails' in r: raise RuntimeError(r['exceptionDetails'])
                return r['result'].get('value')
    def invoke(s, name, **a): return s.js(f"window.__TAURI_INTERNALS__.invoke({json.dumps(name)},{json.dumps(a)})")
    def until(s, e, t=25, what=None):
        end=time.time()+t
        while time.time()<end:
            v=s.js(e)
            if v: return v
            time.sleep(.2)
        s.shot('timeout'); raise TimeoutError(what or e)
    def text(s, x, t=25): return s.until(f"document.body.innerText.includes({json.dumps(x)})",t,x)
    def loc(s, label, scope='document'):
        q=json.dumps(label)
        return s.until(f"""(()=>{{const q={q}; const vis=e=>{{const r=e.getBoundingClientRect();return r.width&&!e.closest('[inert]')}};
          const all=[...({scope}).querySelectorAll('button,[role=tab],[role=checkbox],input')].filter(vis);
          const name=e=>(e.getAttribute('aria-label')||e.innerText||'').trim();
          const e=all.find(e=>name(e)===q)||all.find(e=>name(e).startsWith(q)); if(!e)return null;
          e.scrollIntoView({{block:'nearest'}}); const r=e.getBoundingClientRect(); return [r.x+r.width/2,r.y+r.height/2]}})()""",25,label)
    def tap(s, label):
        s.loc(label); time.sleep(.25); x,y=s.loc(label); s.point(x,y); time.sleep(.35)
    def point(s,x,y):
        ratio,ox,oy=s.frame(); sh(f'input tap {int(x*ratio+ox)} {int(y*ratio+oy)}')
    def frame(s):
        # WebView origin on screen, in physical pixels
        d=s.js('devicePixelRatio'); w=s.js('innerWidth')
        if not hasattr(s,'top') :
            x=sh('uiautomator dump /sdcard/u.xml >/dev/null; cat /sdcard/u.xml'); m=re.search(r'class="android.webkit.WebView"[^>]*bounds="\[(\d+),(\d+)\]',x)
            s.left,s.top=map(int,m.groups())
        return d,s.left,s.top
    def back(s): sh('input keyevent 4'); time.sleep(.5)
    def shot(s,name):
        time.sleep(.4); p=os.path.join(OUT,name+'.png'); open(p,'wb').write(adb('exec-out','screencap','-p',raw=True))
    def rows(s): return s.js("[...document.querySelectorAll('main:not([hidden]) li .app-card .app-name')].map(e=>e.innerText)")
    def chips(s): return s.js("[...document.querySelectorAll('.filters button')].map(e=>e.getAttribute('aria-label'))")
    def scroll(s,v=None):
        m="document.querySelector('main:not([hidden])')"
        return s.js(f"{m}.scrollTop" if v is None else f"({m}.scrollTop={v},{m}.scrollTop)")
    def overflow(s): return s.js("document.documentElement.scrollWidth-innerWidth")
