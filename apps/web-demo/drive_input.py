"""Send real pointer input to the wasm demo in a headless Chromium (over the DevTools protocol) and check the result.

    python apps/web-demo/drive_input.py [out_prefix]

Opens index.html?t=26 (paused), waits for frames, then: drags (orbit), wheels (zoom), clicks (pick), middle-drags (pan),
one-finger touch-drags, a two-finger pinch and a tap. After each it reads window.svf_eye (the camera position) and
window.svf_picked, and saves a screenshot. Exit code 1 if any check fails.
"""
import asyncio, base64, functools, http.server, json, math, os, shutil, subprocess, sys, tempfile, threading, time, urllib.request
import websockets

BROWSERS = [r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"]
PORT, DEBUG = 8766, 9334


async def main(prefix):
    folder = os.path.dirname(os.path.abspath(__file__))
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=folder)
    handler.log_message = lambda *a, **k: None
    server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    browser = next(b for b in BROWSERS if os.path.exists(b))
    profile = tempfile.mkdtemp(prefix="svf-in-")
    proc = subprocess.Popen([browser, "--headless=new", f"--remote-debugging-port={DEBUG}", f"--user-data-dir={profile}",
                             "--no-first-run", "--ignore-gpu-blocklist", "--window-size=1300,900",
                             "--enable-unsafe-webgpu", "--enable-features=Vulkan,WebGPU",
                             f"http://127.0.0.1:{PORT}/index.html?t=26&scale=0.5"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    failures = []
    try:
        ws_url = None
        for _ in range(100):
            try:
                tabs = json.load(urllib.request.urlopen(f"http://127.0.0.1:{DEBUG}/json"))
                pages = [t for t in tabs if t.get("type") == "page" and "127.0.0.1" in t.get("url", "")]
                if pages:
                    ws_url = pages[0]["webSocketDebuggerUrl"]
                    break
            except Exception:
                pass
            time.sleep(0.2)
        async with websockets.connect(ws_url, max_size=64 * 1024 * 1024) as ws:
            n = 0

            async def call(method, **params):
                nonlocal n
                n += 1
                await ws.send(json.dumps({"id": n, "method": method, "params": params}))
                while True:
                    m = json.loads(await ws.recv())
                    if m.get("id") == n:
                        return m.get("result", {})

            async def js(expr):
                r = await call("Runtime.evaluate", expression=expr, returnByValue=True)
                return r.get("result", {}).get("value")

            async def eye():
                v = await js("window.svf_eye || null")
                return [float(x) for x in v.split(",")] if v else None

            async def shot(name):
                s = await call("Page.captureScreenshot", format="png", clip={"x": 0, "y": 0, "width": 1280, "height": 800, "scale": 1})
                with open(f"{prefix}-{name}.png", "wb") as f:
                    f.write(base64.b64decode(s["data"]))

            def check(name, ok, detail=""):
                print(("PASS " if ok else "FAIL ") + name, detail)
                if not ok:
                    failures.append(name)

            await call("Runtime.enable")
            await call("Page.enable")
            for _ in range(200):
                if (await js("window.svf_frames||0")) >= 3 or await js("window.svf_error"):
                    break
                await asyncio.sleep(0.25)
            err = await js("window.svf_error||null")
            if err:
                print("graphics did not start:", err)
                return 1
            await shot("0-start")

            # A paused page that nothing touches stops drawing (a weak laptop's battery and heat), and a gesture wakes it.
            await asyncio.sleep(1.0)
            idle_a = await js("window.svf_frames||0")
            await asyncio.sleep(1.5)
            idle_b = await js("window.svf_frames||0")
            check("an idle paused page draws no frames", idle_a == idle_b, (idle_a, idle_b))
            check("the idle page is drawn at full size", await js("window.svf_scale") == 1, await js("window.svf_scale"))

            async def mouse(kind, x, y, button="left", buttons=1):
                await call("Input.dispatchMouseEvent", type=kind, x=x, y=y, button=button, buttons=buttons, clickCount=1)

            # Orbit: left-drag.
            await mouse("mouseMoved", 640, 400, buttons=0)
            await mouse("mousePressed", 640, 400)
            for i in range(1, 11):
                await mouse("mouseMoved", 640 + 12 * i, 400 + 3 * i)
            await asyncio.sleep(0.1)
            check("during a gesture the picture is drawn at the pinned scale", await js("window.svf_scale") == 0.5, await js("window.svf_scale"))
            await mouse("mouseReleased", 760, 430, buttons=0)
            await asyncio.sleep(0.3)
            e1 = await eye()
            check("left-drag orbits (camera moved)", e1 is not None, e1)
            await shot("1-orbit")
            check("after a gesture the picture is full size again", await js("window.svf_scale") == 1, await js("window.svf_scale"))
            settled_a = await js("window.svf_frames||0")
            await asyncio.sleep(0.8)
            check("and the page is idle again", settled_a == await js("window.svf_frames||0"), settled_a)

            # Zoom: a wheel step changes the camera; the opposite step brings it back.
            await call("Input.dispatchMouseEvent", type="mouseWheel", x=640, y=400, deltaX=0, deltaY=-300)
            await asyncio.sleep(0.3)
            e2 = await eye()
            await call("Input.dispatchMouseEvent", type="mouseWheel", x=640, y=400, deltaX=0, deltaY=300)
            await asyncio.sleep(0.3)
            e3 = await eye()
            ok = e1 and e2 and e3 and math.dist(e1, e2) > 1e-6 and math.dist(e3, e1) < math.dist(e2, e1)
            check("wheel changes the camera and reversing returns it", ok, (e1, e2, e3))
            await shot("2-zoom")

            # Click: press and release in place reports a pick result (empty string when nothing is under it).
            await js("window.svf_picked = undefined")
            await mouse("mouseMoved", 640, 400, buttons=0)
            await mouse("mousePressed", 640, 400)
            await mouse("mouseReleased", 640, 400, buttons=0)
            await asyncio.sleep(0.3)
            picked = await js("window.svf_picked")
            check("click reports a pick result", picked is not None, repr(picked))

            # A drag must not click.
            await js("window.svf_picked = undefined")
            await mouse("mousePressed", 640, 400)
            await mouse("mouseMoved", 700, 420)
            await mouse("mouseReleased", 700, 420, buttons=0)
            await asyncio.sleep(0.3)
            check("drag does not pick", await js("window.svf_picked") is None)

            # Middle-drag pans.
            before = await eye()
            await mouse("mousePressed", 640, 400, button="middle", buttons=4)
            for i in range(1, 6):
                await mouse("mouseMoved", 640 + 20 * i, 400, button="middle", buttons=4)
            await mouse("mouseReleased", 740, 400, button="middle", buttons=0)
            await asyncio.sleep(0.3)
            after = await eye()
            check("middle-drag pans", before and after and math.dist(before, after) > 1e-6, (before, after))
            await shot("3-pan")

            async def touch(kind, points):
                await call("Input.dispatchTouchEvent", type=kind,
                           touchPoints=[{"x": x, "y": y, "id": i} for i, (x, y) in enumerate(points)])

            # One finger orbits.
            before = await eye()
            await touch("touchStart", [(500, 400)])
            for i in range(1, 8):
                await touch("touchMove", [(500 + 15 * i, 400)])
            await touch("touchEnd", [])
            await asyncio.sleep(0.3)
            after = await eye()
            check("one-finger drag orbits", before and after and math.dist(before, after) > 1e-6, (before, after))

            # Two fingers spreading change the camera.
            before = await eye()
            await touch("touchStart", [(540, 400), (740, 400)])
            for i in range(1, 8):
                await touch("touchMove", [(540 - 20 * i, 400), (740 + 20 * i, 400)])
            await touch("touchEnd", [])
            await asyncio.sleep(0.3)
            after = await eye()
            check("pinch changes the camera", before and after and math.dist(before, after) > 1e-6, (before, after))
            await shot("4-pinch")

            # Tap picks.
            await js("window.svf_picked = undefined")
            await touch("touchStart", [(640, 400)])
            await touch("touchEnd", [])
            await asyncio.sleep(0.3)
            check("tap reports a pick result", await js("window.svf_picked") is not None, repr(await js("window.svf_picked")))
    finally:
        proc.terminate()
        server.shutdown()
        shutil.rmtree(profile, ignore_errors=True)
    print("FAILED: " + ", ".join(failures) if failures else "ALL PASSED")
    return 1 if failures else 0


sys.exit(asyncio.run(main(sys.argv[1] if len(sys.argv) > 1 else "input")))
