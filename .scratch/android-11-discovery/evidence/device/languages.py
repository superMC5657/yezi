import sys; sys.path.insert(0,r'.')
from d import *
a=App(); r=a.invoke('search_online',query='yt-dlp',page=1,force=False); print(len(r['items']),r['stale'],r['cached_at'],r['error'],r['duplicates']); a.invoke('search_history',change={'record':'yt-dlp'})
b=a.invoke('trend_board',board='weekly',language='Rust',force=False); print('rust weekly',b['status'],[i['name'] for i in b['items']][:5]); b=a.invoke('trend_board',board='rising',language='Rust',force=False); print('rust rising',b['status'],[i['name'] for i in b['items']][:5])
