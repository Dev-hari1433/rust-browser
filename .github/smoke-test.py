"""Starts the minified app on the connected device and opens pages in it.

The instrumented tests run in the debug app. This one finds what only R8 can break:
missing classes, native methods that no longer fit, and resources that were removed.
It needs nothing in the app, because it watches from outside: a web server on this
computer that sees which pages are asked for, and the texts on the screen.
"""

import http.server
import os
import re
import subprocess
import sys
import threading
import time

APP = "dev.rustbrowser.phone"
PORT = 8765
PAGES = {
    "/start": "<title>start</title><body style='margin:0'><a href='/next' "
    "style='display:block;height:100vh;background:#ff0'></a><script>fetch('/script-ran')</script>",
    "/next": "<title>next</title><body style='background:#0f0'><script>fetch('/next-ran')</script>",
}
requests = []


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        requests.append(self.path)
        body = PAGES.get(self.path, "").encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def adb(*arguments):
    result = subprocess.run(["adb", *arguments], capture_output=True, timeout=60)
    return result.stdout.decode(errors="replace")


def wait_until(what, condition, seconds=90):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if condition():
            print("ok:", what, flush=True)
            return
        time.sleep(1)
    screenshot("smoke-failure")
    log = adb("logcat", "-d", "-t", "400")
    sys.exit(f"Timed out until {what}; requests: {requests}\n{log}")


def screenshot(name):
    with open(f"results/screenshots/{name}.png", "wb") as file:
        subprocess.run(["adb", "exec-out", "screencap", "-p"], stdout=file, timeout=60)


def bounds(label):
    """The middle of what has this text or description on screen, or None."""
    adb("shell", "uiautomator", "dump", "/sdcard/screen.xml")
    screen = adb("shell", "cat", "/sdcard/screen.xml")
    nodes = re.findall(r"<node [^>]*>", screen)
    # Compose may join the texts of a row, so that the label is only a part of them.
    for pattern in (f'="{label}"', f'(text|content-desc)="[^"]*{label}'):
        for node in nodes:
            if re.search(pattern, node):
                left, top, right, bottom = map(int, re.findall(r"\d+", node.rpartition("bounds=")[2])[:4])
                return (left + right) // 2, (top + bottom) // 2
    return None


def tap(label):
    wait_until(f"'{label}' is on screen", lambda: bounds(label))
    x, y = bounds(label)
    adb("shell", "input", "tap", str(x), str(y))


def main(apk):
    os.makedirs("results/screenshots", exist_ok=True)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    print(adb("install", "-r", apk))
    adb("reverse", f"tcp:{PORT}", f"tcp:{PORT}")
    adb("logcat", "-c")

    print(adb("shell", "am", "start", "-W", "-n", f"{APP}/dev.rustbrowser.MainActivity"))
    wait_until("the start page is shown", lambda: bounds("Add site"))
    screenshot("smoke-start")
    adb("shell", "am", "start", "-a", "android.intent.action.VIEW", "-d", f"http://127.0.0.1:{PORT}/start", "-p", APP)
    wait_until("the page and its script run", lambda: "/script-ran" in requests)
    time.sleep(3)
    screenshot("smoke-page")
    size = re.findall(r"(\d+)x(\d+)", adb("shell", "wm", "size"))[-1]
    adb("shell", "input", "tap", str(int(size[0]) // 2), str(int(size[1]) // 2))
    wait_until("the link was followed", lambda: "/next-ran" in requests)

    # Settings are in the menu, and use what is read from Rust and saved there.
    tap("Menu")
    wait_until("the menu is open", lambda: bounds("Bookmarks"))
    screenshot("smoke-menu")
    tap("History")
    wait_until("the visits are listed", lambda: bounds("next"))
    screenshot("smoke-history")

    log = adb("logcat", "-d")
    bad = [
        line for line in log.splitlines()
        if re.search(r"FATAL EXCEPTION|UnsatisfiedLinkError|ClassNotFoundException|NoClassDefFoundError|NoSuchMethodError", line)
        and ("AndroidRuntime" in line or "RustBrowser" in line)
    ]
    if bad or not adb("shell", "pidof", APP).strip():
        sys.exit("The app crashed:\n" + "\n".join(bad) + adb("logcat", "-d", "-t", "400"))
    print("The minified app works.")


main(sys.argv[1])
