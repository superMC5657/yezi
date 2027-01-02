"""Forwards 7899 to the local proxy; the delay in seconds is read from a file before every upstream chunk."""
import asyncio,sys
F=sys.argv[1]
def d():
    try: return float(open(F).read())
    except Exception: return 0
async def pipe(r,w,slow):
    try:
        while b:=await r.read(65536):
            if slow:
                await asyncio.sleep(d())
                if d()<0: break
            w.write(b); await w.drain()
    except Exception: pass
    finally: w.close()
async def conn(r,w):
    if d()<0: w.close(); return
    try: a,b=await asyncio.open_connection('127.0.0.1',7890)
    except Exception: w.close(); return
    await asyncio.gather(pipe(r,b,True),pipe(a,w,False))
async def main():
    async with await asyncio.start_server(conn,'127.0.0.1',7899) as s: await s.serve_forever()
asyncio.run(main())
