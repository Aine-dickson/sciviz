"""Drive the wasm demo in a real browser (Brave, or any Chromium) over the DevTools protocol and save a screenshot.

    python apps/web-demo/drive.py <seconds> <out.png> [--frames N] [--backend webgpu|webgl]

Serves apps/web-demo on a local port, starts the browser headless with a throw-away profile, opens
index.html?t=<seconds>, waits until the page reports N drawn frames (window.svf_frames), saves the canvas as PNG and
prints what the page reported. Needs the `websockets` package. Build first: see apps/web-demo/README.md.
"""
import argparse, asyncio, base64, functools, http.server, json, os, shutil, subprocess, sys, tempfile, threading, time, urllib.request

import websockets

BROWSERS = [
    r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
    r"C:\Program Files\Google\Chrome\Application\chrome.exe",
    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
]


def serve(folder, port):
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=folder)
    handler.log_message = lambda *a, **k: None
    server = http.server.ThreadingHTTPServer(("127.0.0.1", port), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


async def run(args):
    folder = os.path.dirname(os.path.abspath(__file__))
    server = serve(folder, args.port)
    browser = next((b for b in BROWSERS if os.path.exists(b)), None)
    if not browser:
        sys.exit("no Chromium browser found")
    profile = tempfile.mkdtemp(prefix="svf-web-")
    flags = ["--headless=new", f"--remote-debugging-port={args.debug_port}", f"--user-data-dir={profile}",
             "--no-first-run", "--ignore-gpu-blocklist", "--window-size=1300,900"]
    flags += ["--enable-unsafe-webgpu", "--enable-features=Vulkan,WebGPU"]
    url = f"http://127.0.0.1:{args.port}/index.html?t={args.seconds}" + ("&play=1" if args.play else "") + ("&nogpu=1" if args.backend == "webgl" else "") + (f"&bundle={args.bundle}" if args.bundle else "")
    proc = subprocess.Popen([browser, *flags, url], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        ws_url = None
        for _ in range(100):
            try:
                tabs = json.load(urllib.request.urlopen(f"http://127.0.0.1:{args.debug_port}/json"))
                pages = [t for t in tabs if t.get("type") == "page" and "127.0.0.1" in t.get("url", "")]
                if pages:
                    ws_url = pages[0]["webSocketDebuggerUrl"]
                    break
            except Exception:
                pass
            time.sleep(0.2)
        if not ws_url:
            sys.exit("the browser did not open the page")
        async with websockets.connect(ws_url, max_size=64 * 1024 * 1024) as ws:
            counter = 0
            logs = []

            async def call(method, **params):
                nonlocal counter
                counter += 1
                await ws.send(json.dumps({"id": counter, "method": method, "params": params}))
                while True:
                    message = json.loads(await ws.recv())
                    if message.get("method") == "Runtime.consoleAPICalled":
                        logs.append(" ".join(str(a.get("value", a.get("description", ""))) for a in message["params"]["args"]))
                    if message.get("id") == counter:
                        return message.get("result", {})

            await call("Runtime.enable")
            await call("Page.enable")
            report = {}
            started = time.time()
            first = None
            while time.time() - started < args.timeout:
                r = await call("Runtime.evaluate", expression="""(() => { let context = 'not yet'; if (window.svf_frames) try { const c = document.getElementById('svf-canvas'); context = c.getContext('webgl2') ? 'webgl2' : (c.getContext('webgpu') ? 'webgpu' : 'unknown'); } catch (e) { context = 'error ' + e; } return JSON.stringify({frames: window.svf_frames||0, error: window.svf_error||null, time: window.svf_time??null, navigator_gpu: !!navigator.gpu, context}); })()""", returnByValue=True)
                if "value" not in r.get("result", {}):
                    print(json.dumps(r)[:400]); break
                report = json.loads(r["result"]["value"])
                if first is None and report["frames"] > 0:
                    first = (time.time(), report["frames"])
                if report["error"] or report["frames"] >= args.frames:
                    if first and report["frames"] > first[1] + 10:
                        report["fps"] = round((report["frames"] - first[1]) / (time.time() - first[0]), 1)
                    break
                await asyncio.sleep(0.25)
            shot = await call("Page.captureScreenshot", format="png", clip={"x": 0, "y": 0, "width": 1280, "height": 800, "scale": 1})
            with open(args.out, "wb") as f:
                f.write(base64.b64decode(shot["data"]))
            report["console"] = [l for l in logs if l][:8]
            print(json.dumps(report))
    finally:
        proc.terminate()
        server.shutdown()
        shutil.rmtree(profile, ignore_errors=True)


p = argparse.ArgumentParser()
p.add_argument("seconds")
p.add_argument("out")
p.add_argument("--frames", type=int, default=3)
p.add_argument("--backend", default="webgpu")
p.add_argument("--play", action="store_true")
p.add_argument("--bundle", default=None)
p.add_argument("--timeout", type=float, default=60)
p.add_argument("--port", type=int, default=8765)
p.add_argument("--debug-port", type=int, default=9333)
asyncio.run(run(p.parse_args()))
