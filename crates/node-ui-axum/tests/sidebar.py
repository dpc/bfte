#!/usr/bin/env python3
"""Offline browser regression using production Maud markup and bundled Alpine.

Run from the repository root:
  nix-shell -p 'python3.withPackages (ps: [ ps.selenium ])' chromium \
    chromedriver --run 'python3 crates/node-ui-axum/tests/sidebar.py'

Only a temporary localhost fixture server is used; no BFTE node is started.
"""

import functools
import http.server
import os
import shutil
import subprocess
import tempfile
import threading

from selenium import webdriver
from selenium.webdriver.common.by import By
from selenium.webdriver.common.keys import Keys
from selenium.webdriver.support.ui import WebDriverWait


class Fixtures(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/ui":
            self.path = "/overview.html"
        elif self.path in ("/ui/invite", "/ui/module/7", "/ui/module/9"):
            self.path = "/module.html"
        super().do_GET()

    def log_message(self, *_args):
        pass


def run(directory):
    subprocess.run(
        ["cargo", "test", "-q", "-p", "bfte-node-ui-axum",
         "export_sidebar_fixtures", "--", "--ignored"],
        env={**os.environ, "BFTE_SIDEBAR_FIXTURES": directory},
        check=True,
    )
    server = http.server.ThreadingHTTPServer(
        ("127.0.0.1", 0),
        functools.partial(Fixtures, directory=directory),
    )
    threading.Thread(target=server.serve_forever, daemon=True).start()
    options = webdriver.ChromeOptions()
    options.binary_location = shutil.which("chromium")
    options.add_argument("--headless=new")
    options.add_argument("--no-sandbox")
    options.add_argument("--disable-dev-shm-usage")
    options.set_capability("goog:loggingPrefs", {"browser": "ALL"})
    browser = webdriver.Chrome(options=options)
    wait = WebDriverWait(browser, 10)
    base = f"http://127.0.0.1:{server.server_port}"

    def states():
        return browser.execute_script(
            "return ['general', 'modules'].map("
            "id => document.getElementById('bfte-nav-' + id).open)"
        )

    def ready():
        wait.until(lambda d: d.execute_script(
            "return !!document.getElementById('bfte-nav-modules')._x_dataStack"
        ))

    def toggle(group, keyboard=False):
        summary = browser.find_element(By.CSS_SELECTOR, f"#bfte-nav-{group} summary")
        before = states()
        if keyboard:
            summary.send_keys(Keys.SPACE)
        else:
            summary.click()
        wait.until(lambda _: states() != before)

    def saved(expected):
        wait.until(lambda d: d.execute_script(
            "return ['general', 'modules'].map("
            "id => localStorage.getItem('bfte-nav-' + id))"
        ) == [str(value).lower() for value in expected])

    def pageshow(persisted):
        browser.execute_script(
            "window.dispatchEvent(new PageTransitionEvent('pageshow', {persisted: arguments[0]}))",
            persisted,
        )

    try:
        browser.get(base + "/ui")
        ready()
        assert states() == [True, False], states()
        toggle("general")
        toggle("general")
        toggle("modules")
        saved([True, True])
        # Real navigation to a second fixture with a different module list.
        browser.find_element(By.LINK_TEXT, "Invite Code").click()
        ready()
        assert states() == [True, True], states()
        toggle("general", keyboard=True)
        saved([False, True])
        browser.find_element(By.LINK_TEXT, "7. Metadata").click()
        ready()
        assert states() == [False, True], states()
        browser.refresh()
        ready()
        assert states() == [False, True], states()
        toggle("modules", keyboard=True)
        saved([False, False])
        browser.get(base + "/ui")
        ready()
        assert states() == [False, False], states()
        toggle("general")
        saved([True, False])
        browser.find_element(By.LINK_TEXT, "Invite Code").click()
        ready()
        assert states() == [True, False], states()

        # Exercise the back/forward-cache hook without relying on browser cache heuristics.
        browser.execute_script(
            "localStorage.setItem('bfte-nav-general', 'false');"
            "localStorage.setItem('bfte-nav-modules', 'true');"
        )
        pageshow(False)
        assert states() == [True, False], states()
        pageshow(True)
        assert states() == [False, True], states()

        # Malformed preferences must not override defaults.
        browser.execute_script(
            "localStorage.setItem('bfte-nav-general', 'garbage');"
            "localStorage.setItem('bfte-nav-modules', 'garbage');"
        )
        browser.refresh()
        ready()
        assert states() == [True, False], states()

        # Access-denied reads and writes leave native mouse/keyboard controls usable.
        browser.execute_cdp_cmd("Page.addScriptToEvaluateOnNewDocument", {
            "source": "Object.defineProperty(window, 'localStorage', {get() {"
                      "throw new DOMException('Denied', 'SecurityError'); }});"
        })
        browser.refresh()
        ready()
        assert states() == [True, False], states()
        toggle("modules", keyboard=True)
        toggle("general")
        assert states() == [False, True], states()
        errors = [entry for entry in browser.get_log("browser")
                  if entry["level"] == "SEVERE" and "favicon.ico" not in entry["message"]]
        assert not errors, errors
        print("PASS: independent groups, navigation, reload, back/forward-cache restore, dynamic modules, "
              "keyboard, malformed preferences, denied storage")
    except Exception:
        print("Browser errors:", browser.get_log("browser"))
        print("Current markup:", browser.find_element(By.TAG_NAME, "body").get_attribute("innerHTML"))
        raise
    finally:
        browser.quit()
        server.shutdown()
        server.server_close()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="bfte-sidebar-") as directory:
        run(directory)
