import re,time
from d import sh
def dump(): return sh('uiautomator dump /sdcard/u.xml >/dev/null 2>&1; cat /sdcard/u.xml')
def node(**k):
    for n in re.findall(r'<node [^>]*>',dump()):
        g=dict(re.findall(r'([\w-]+)="([^"]*)"',n))
        if all((v in g.get(x.replace('_','-'),'')) for x,v in k.items()):
            a,b,c,d=map(int,re.findall(r'\d+',g['bounds'])); return ((a+c)//2,(b+d)//2,g)
def wait(t=20,**k):
    e=time.time()+t
    while time.time()<e:
        n=node(**k)
        if n: return n
        time.sleep(.3)
    raise TimeoutError(k)
def press(**k): x,y,g=wait(**k); sh(f'input tap {x} {y}'); time.sleep(.6); return g
