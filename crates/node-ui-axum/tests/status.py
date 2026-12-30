#!/usr/bin/env python3
"""Offline Overview regression using production Rust snapshots and Alpine.

Run from the repository root:
  nix-shell -p 'python3.withPackages (ps: [ ps.selenium ])' chromium \
    chromedriver --run 'python3 crates/node-ui-axum/tests/status.py'

No BFTE node is started and no administrative form is submitted.
"""

import functools
import http.server
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading
import time

from selenium import webdriver
from selenium.common.exceptions import StaleElementReferenceException
from selenium.webdriver.common.by import By
from selenium.webdriver.support.ui import WebDriverWait


class Fixtures(http.server.SimpleHTTPRequestHandler):
    mode = "first"
    requests = 0
    generation = 0
    condition = threading.Condition()

    def do_GET(self):
        if self.path == "/ui/status":
            with self.condition:
                type(self).requests += 1
                mode = self.mode
            if mode == "renew_redirect":
                self.send_response(303)
                self.send_header("Location", "/ui/login")
                self.end_headers()
                return
            if mode in ("error", "html"):
                self.send_response(503 if mode == "error" else 200)
                self.send_header("Content-Type", "text/html")
                self.end_headers()
                self.wfile.write(b"<p>Not a status stream</p>")
                return
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            generation = -1
            first_frame = True
            try:
                while True:
                    with self.condition:
                        self.condition.wait_for(
                            lambda: generation != self.generation, timeout=1,
                        )
                        mode = self.mode
                        changed = generation != self.generation
                        generation = self.generation
                    if mode in ("error", "html", "disconnect"):
                        return
                    if mode == "silent":
                        continue
                    if changed:
                        if not first_frame and mode in ("renew", "renew_redirect"):
                            # Leave the old response open: the client must not wait for EOF.
                            body = Path(self.directory, "renew.sse").read_bytes()
                        elif mode in ("first", "second", "renew"):
                            name = "second" if mode == "renew" else mode
                            body = Path(self.directory, name + ".sse").read_bytes()
                        else:
                            body = b"data: <p>Not a status fragment</p>\n\n"
                        first_frame = False
                    else:
                        body = b": heartbeat\r\n\r\n"
                    # Exercise framing across network reads, not only whole events.
                    for chunk in (body[:3], body[3:-1], body[-1:]):
                        self.wfile.write(chunk)
                        self.wfile.flush()
            except (BrokenPipeError, ConnectionResetError):
                pass
            return
        if self.path == "/ui":
            self.path = "/overview.html"
        super().do_GET()

    def log_message(self, *_args):
        pass


def run(directory):
    subprocess.run(
        ["cargo", "test", "-q", "-p", "bfte-node-ui-axum",
         "export_status_fixtures", "--", "--ignored"],
        env={**os.environ, "BFTE_STATUS_FIXTURES": directory},
        check=True,
    )
    server = http.server.ThreadingHTTPServer(
        ("127.0.0.1", 0), functools.partial(Fixtures, directory=directory),
    )
    threading.Thread(target=server.serve_forever, daemon=True).start()
    options = webdriver.ChromeOptions()
    options.binary_location = shutil.which("chromium")
    options.add_argument("--headless=new")
    options.add_argument("--no-sandbox")
    options.add_argument("--disable-dev-shm-usage")
    options.set_capability("goog:loggingPrefs", {"browser": "ALL"})
    browser = webdriver.Chrome(options=options)
    wait = WebDriverWait(browser, 55)
    base = f"http://127.0.0.1:{server.server_port}"
    first, second = ["10", "9", "8", "7"], ["20", "19", "18", "17"]

    def values():
        try:
            return [e.text for e in browser.find_elements(
                By.CSS_SELECTOR, "#consensus-status-values span")]
        except StaleElementReferenceException:
            # A live update replaced the fragment mid-read. Poll the new one.
            return None

    def message():
        return browser.find_element(By.CSS_SELECTOR, "[role=status]").text

    def mode(name):
        with Fixtures.condition:
            Fixtures.mode = name
            Fixtures.generation += 1
            Fixtures.condition.notify_all()

    def count():
        with Fixtures.condition:
            return Fixtures.requests

    def settle():
        wait.until(lambda d: d.execute_script("return window.streamProbe.pending === 0"))

    # Observe the actual transport without replacing it.
    browser.execute_cdp_cmd("Page.addScriptToEvaluateOnNewDocument", {
        "source": """
            window.streamProbe = {pending: 0, maximum: 0, aborted: 0};
            const originalFetch = window.fetch;
            window.fetch = (...args) => {
                const p = window.streamProbe;
                p.maximum = Math.max(p.maximum, ++p.pending);
                args[1].signal.addEventListener('abort', () => {
                    p.pending--; p.aborted++;
                }, {once: true});
                return originalFetch(...args);
            };
        """
    })
    try:
        browser.execute_cdp_cmd("Emulation.setScriptExecutionDisabled", {"value": True})
        browser.get(base + "/ui")
        assert values() == first
        assert "require JavaScript" in message()
        assert count() == 0
        browser.execute_cdp_cmd("Emulation.setScriptExecutionDisabled", {"value": False})
        browser.refresh()
        wait.until(lambda _: "Live status" in message())
        browser.find_element(By.CSS_SELECTOR, "#bfte-nav-modules summary").click()
        initial_requests = count()
        mode("second")
        wait.until(lambda _: values() == second)
        assert count() == initial_requests, "changed values must arrive on the existing stream"
        assert browser.execute_script("return document.getElementById('bfte-nav-modules').open")
        assert browser.execute_script("return window.streamProbe.maximum") == 1

        # A scheduled renewal reconnects immediately without losing live status.
        mode("first")
        wait.until(lambda _: values() == first)
        browser.execute_script('''
            const status = document.querySelector('[role=status] span');
            window.statusMessages = [];
            new MutationObserver(() => statusMessages.push(status.textContent))
                .observe(status, { childList: true });
        ''')
        previous = count()
        mode("renew")
        WebDriverWait(browser, 3).until(lambda _: values() == second)
        assert count() == previous + 1
        assert "Live status" in message()
        assert browser.execute_script(
            "return statusMessages.every(text => !text.includes('Reconnecting'))"
        )
        assert browser.execute_script("return window.streamProbe.maximum") == 1

        # Errors and unexpected success bodies cannot overwrite the last values.
        for failure in ("disconnect", "error", "invalid", "html"):
            mode(failure)
            wait.until(lambda _: "Reconnecting" in message())
            assert values() == second
            # Ensure the retry observes HTTP errors/wrong content type, too.
            failed = count()
            if failure in ("error", "html"):
                wait.until(lambda _: count() > failed)
            mode("first")
            wait.until(lambda _: values() == first and "Live status" in message())
            mode("second")
            wait.until(lambda _: values() == second)

        # Timeout and recovery exercise the actual AbortController and scheduler.
        mode("silent")
        wait.until(lambda _: "Reconnecting" in message())
        assert values() == second
        assert browser.execute_script("return window.streamProbe.aborted") >= 1
        mode("first")
        wait.until(lambda _: values() == first and "Live status" in message())

        # The real visibility event pauses background tabs and resumes on return.
        original = browser.current_window_handle
        browser.switch_to.new_window("tab")
        settle_count = count()
        time.sleep(3)
        assert count() == settle_count
        browser.close()
        browser.switch_to.window(original)
        wait.until(lambda _: count() > settle_count)

        # Page lifecycle cancellation must also work for back/forward cache use.
        wait.until(lambda d: d.execute_script("return window.streamProbe.pending === 1"))
        browser.execute_script("window.dispatchEvent(new PageTransitionEvent('pagehide'))")
        settle()
        stopped = count()
        time.sleep(3)
        assert count() == stopped
        mode("first")
        browser.execute_script("window.dispatchEvent(new PageTransitionEvent('pageshow'))")
        wait.until(lambda _: count() > stopped)
        wait.until(lambda _: "Live status" in message())

        # Expired sessions never inject the login page or keep reconnecting.
        mode("renew_redirect")
        WebDriverWait(browser, 3).until(lambda _: "Reload to continue" in message())
        stopped = count()
        time.sleep(6)
        assert count() == stopped
        assert values() == first
        mode("second")
        browser.find_element(By.LINK_TEXT, "Reload Overview").click()
        wait.until(lambda _: values() == second)
        assert browser.execute_script("return document.getElementById('bfte-nav-modules').open")

        wait.until(lambda d: d.execute_script("return window.streamProbe.pending === 1"))
        browser.execute_script("document.querySelector('[data-status-url]').remove()")
        settle()
        stopped = count()
        time.sleep(3)
        assert count() == stopped
        assert browser.execute_script("return window.streamProbe.maximum") == 1
        errors = [e for e in browser.get_log("browser")
                  if e["level"] == "SEVERE"
                  and "favicon.ico" not in e["message"]
                  and "503" not in e["message"]]
        assert not errors, errors
        print("PASS: watch-backed live values on one SSE stream, fallback, sidebar preservation, "
              "lease renewal, unmarked EOF, HTTP errors, malformed events, idle timeout/reconnect, "
              "visibility, page lifecycle, "
              "session redirect/reload, component removal")
    except Exception:
        print("Browser errors:", browser.get_log("browser"))
        print("Current markup:", browser.find_element(By.TAG_NAME, "body").get_attribute("innerHTML"))
        raise
    finally:
        browser.quit()
        server.shutdown()
        server.server_close()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="bfte-status-") as directory:
        run(directory)
