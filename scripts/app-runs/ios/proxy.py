# TCP proxy 5214 -> 5215 (tls.mjs). The mode file: "ok" | "slow <bytes/s>" | "down"
import asyncio, sys
F=sys.argv[1]
def mode():
    try: return open(F).read().split() or ["ok"]
    except OSError: return ["ok"]
async def pipe(r,w,slow,w2):
    try:
        while True:
            m=mode()
            if m[0]=="down": break
            # slow only bulk answers: the first 100 kB of a connection pass freely
            n=65536; d=await r.read(n)
            if not d: break
            slow["n"]+=len(d)
            if m[0]=="slow" and slow["on"] and slow["n"]>200_000: await asyncio.sleep(len(d)/int(m[1]))
            w.write(d); await w.drain()
    except Exception: pass
    finally:
        for x in (w,w2):
            try: x.close()
            except Exception: pass
async def conn(r,w):
    if mode()[0]=="down": w.transport.abort(); return
    try: r2,w2=await asyncio.open_connection("localhost",5215)
    except OSError: w.transport.abort(); return
    async def watch():
        while not w.is_closing():
            if mode()[0]=="down": w.transport.abort(); w2.transport.abort(); return
            await asyncio.sleep(.1)
    t=asyncio.ensure_future(watch())
    await asyncio.gather(pipe(r,w2,{"n":0,"on":False},w),pipe(r2,w,{"n":0,"on":True},w2)); t.cancel()
async def main():
    s=await asyncio.start_server(conn,"localhost",5214)
    async with s: await s.serve_forever()
asyncio.run(main())
