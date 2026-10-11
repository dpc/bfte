#!/usr/bin/env python3
"""Check the production shell with bundled Pico/style and real form content.

Run from the repository root:
  nix-shell -p 'python3.withPackages (ps: [ ps.selenium ])' chromium \
    chromedriver --run 'python3 crates/node-ui-axum/tests/responsive.py'

Only temporary offline fixtures are served; no BFTE node is started. Content
overflow is measured, not prohibited: long tokens/tables are outside this fix.
"""

import functools
import http.server
import json
import os
import shutil
import subprocess
import tempfile
import threading

from selenium import webdriver
from selenium.webdriver.common.by import By
from selenium.webdriver.support.ui import WebDriverWait


class Fixtures(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_args):
        pass


def run(directory):
    subprocess.run(
        ["cargo", "test", "-q", "-p", "bfte-node-ui-axum",
         "export_form_fixtures", "--", "--ignored"],
        env={**os.environ, "BFTE_FORM_FIXTURES": directory},
        check=True,
    )
    shutil.copytree("crates/node-ui-axum/assets", os.path.join(directory, "assets"))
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
    wait = WebDriverWait(browser, 10)
    base = f"http://127.0.0.1:{server.server_port}"
    results = []

    def scroll_to_last_control():
        control = [e for e in browser.find_elements(
            By.CSS_SELECTOR, "main input, main textarea, main button"
        ) if e.is_displayed()][-1]
        browser.execute_script("arguments[0].scrollIntoView({block: 'center'})", control)
        assert browser.execute_script("""
            const r = arguments[0].getBoundingClientRect();
            return r.bottom > 0 && r.top < innerHeight;
        """, control)

    def measure():
        return browser.execute_script("""
            const box = el => {
                const r = el.getBoundingClientRect();
                return {x: r.x, y: r.y, right: r.right, bottom: r.bottom,
                        width: r.width, height: r.height};
            };
            const nav = document.querySelector('header nav');
            return {
                width: innerWidth, axis: getComputedStyle(document.body).flexDirection,
                header: box(document.querySelector('body > header')),
                main: box(document.querySelector('body > main')),
                nav: nav && box(nav),
                position: nav && getComputedStyle(nav).position,
                overflow: Math.max(0, document.documentElement.scrollWidth -
                                   document.documentElement.clientWidth),
                dpr: devicePixelRatio
            };
        """)

    def check_layout(page, width, expanded=None):
        browser.execute_cdp_cmd("Emulation.setDeviceMetricsOverride", {
            "width": width, "height": 800, "deviceScaleFactor": 1, "mobile": False,
        })
        browser.get(base + "/" + page)
        if expanded is not None:
            wait.until(lambda d: d.execute_script(
                "return !!document.getElementById('bfte-nav-modules')._x_dataStack"
            ))
            for group, opened in zip(("general", "modules"), expanded):
                element = browser.find_element(By.CSS_SELECTOR, f"#bfte-nav-{group}")
                if element.get_attribute("open") != ("true" if opened else None):
                    element.find_element(By.TAG_NAME, "summary").click()
            wait.until(lambda d: d.execute_script(
                "return [...document.querySelectorAll('header details')].map(e => e.open)"
            ) == list(expanded))
        browser.execute_script("window.scrollTo(0, 0)")
        m = measure()
        assert m["width"] == width, m
        assert m["axis"] == ("column" if width < 992 else "row"), m
        assert 0 < m["main"]["width"], m
        if width < 992:
            assert m["header"]["bottom"] <= m["main"]["y"] + 1, m
            assert 0 <= m["main"]["x"] and m["main"]["right"] <= m["header"]["right"] + 1, m
            if m["nav"]:
                assert m["position"] == "static", m
        elif m["nav"]:
            assert m["header"]["right"] <= m["main"]["x"] + 1, m
            assert m["position"] == "sticky", m
            assert abs(m["nav"]["height"] - 800) < 1, m
        else:
            assert 0 <= m["main"]["x"] and m["main"]["right"] <= width, m

        # Scroll real long form content to the end and check its last control is
        # reachable. Record sidebar position rather than fixing existing sticky
        # containment behavior, which is outside this shell-axis change.
        scroll_to_last_control()
        if m["nav"]:
            m["scrolled_nav_y"] = measure()["nav"]["y"]
        # Record horizontal scroll separately from the shell's restored axis.
        browser.execute_script("window.scrollTo(100000, window.scrollY)")
        m["horizontal_scroll"] = browser.execute_script("return window.scrollX")
        m.update(page=page, expanded=expanded)
        results.append(m)

    try:
        for width in (320, 768, 991, 992, 1440):
            for expanded in ((False, False), (True, False), (False, True), (True, True)):
                check_layout("responsive.html", width, expanded)
            for page in ("login.html", "unlock.html", "init.html"):
                check_layout(page, width)

        # Chrome's native page zoom, not CSS zoom or a pinch-scale emulation.
        browser.execute_cdp_cmd("Emulation.clearDeviceMetricsOverride", {})
        browser.set_window_size(1440, 900)
        browser.get("chrome://settings/")
        browser.execute_script("chrome.settingsPrivate.setDefaultZoom(2)")
        for page in ("responsive.html", "login.html", "unlock.html"):
            browser.get(base + "/" + page)
            m = measure()
            assert m["dpr"] >= 1.9, m
            assert m["width"] < 992 and m["axis"] == "column", m
            assert m["header"]["bottom"] <= m["main"]["y"] + 1, m
            scroll_to_last_control()
            m.update(page=page, zoom=2)
            results.append(m)
        errors = [e for e in browser.get_log("browser") if e["level"] == "SEVERE"]
        assert not errors, errors
        print(json.dumps(results, indent=2))
        print(f"PASS: {len(results)} production-shell cases, breakpoint, group states, "
              "forms, no-navbar pages, native 200% zoom, vertical/horizontal scroll")
    finally:
        browser.quit()
        server.shutdown()
        server.server_close()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="bfte-responsive-") as directory:
        run(directory)
