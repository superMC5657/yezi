import sys,time,json,os; os.environ.setdefault('OUT',r'C:\Y12R\device'); sys.path.insert(0,r'C:\Y12R\rv')
from d import *
T0=time.time(); log=lambda *x: print(round(time.time()-T0,1),*x,flush=True)
M="document.querySelector('main:not([hidden])')"
def find(a,q,name):
    a.text('发现',60); time.sleep(1)
    a.tap('发现')
    if not a.js("!!document.querySelector('input[type=search]')"): a.tap('搜索应用'); time.sleep(.6)
    x,y=a.js("(()=>{const r=document.querySelector('input[type=search]').getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]})()"); a.point(x,y); sh('input keycombination 113 29; input keyevent 67')
    sh('input text '+q); time.sleep(1); sh('input keyevent 66'); time.sleep(.5); a.tap('查看 '+name+' 详情')
def bring(a,sel,block='center'):
    a.until(f"!!{M}.querySelector({json.dumps(sel)})",30); a.js(f"{M}.querySelector({json.dumps(sel)}).scrollIntoView({{block:'{block}'}})"); time.sleep(.5)
def center(a,expr): return a.js(f"(()=>{{const r=({expr}).getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]}})()")
