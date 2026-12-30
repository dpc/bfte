#!/usr/bin/env python3
"""Isolated form lifecycle regression: production Maud and exact bundled Alpine.

Run from the repository root:
  nix-shell -p 'python3.withPackages (ps: [ ps.selenium ])' chromium \
    chromedriver --run 'python3 crates/node-ui-axum/tests/form_errors.py'

No node, real credentials, consensus submissions, or deployment is involved.
Responses are scripted, not live backend integration tests. Extractor errors
come from real Axum extraction + hypermedia middleware; setter and RPC errors come from
the real handlers with a synthetic rejecting module. Redirects only check the
unchanged browser navigation contract, not authentication or backend policy.
"""

import functools
import http.server
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading
from urllib.parse import parse_qs

from selenium import webdriver
from selenium.common.exceptions import StaleElementReferenceException
from selenium.webdriver.common.by import By
from selenium.webdriver.support.ui import Select, WebDriverWait

sys.dont_write_bytecode = True
from generated_mnemonic import check_generated_mnemonic
from sensitive_values import check_sensitive_values


class Fixtures(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/ui/module/7":
            self.path = "/module.html"
        super().do_GET()

    def do_POST(self):
        payload = self.rfile.read(int(self.headers["Content-Length"])).decode()
        self.server.submissions.append((self.path, parse_qs(payload)))
        status, filename = self.server.outcome
        self.send_response(status)
        if status == 303:
            self.send_header("Location", "/done.html")
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        if filename:
            self.wfile.write((Path(self.directory) / filename).read_bytes())

    def log_message(self, *_args):
        pass


def run(directory):
    subprocess.run(
        ["cargo", "test", "-q", "-p", "bfte-node-ui-axum",
         "export_form_fixtures", "--", "--ignored"],
        env={**os.environ, "BFTE_FORM_FIXTURES": directory}, check=True,
    )
    shutil.copytree("crates/node-ui-axum/assets", Path(directory) / "assets")
    server = http.server.ThreadingHTTPServer(
        ("127.0.0.1", 0), functools.partial(Fixtures, directory=directory))
    server.submissions = []
    server.outcome = (400, "error-first.html")
    threading.Thread(target=server.serve_forever, daemon=True).start()
    options = webdriver.ChromeOptions()
    options.binary_location = shutil.which("chromium")
    options.add_argument("--headless=new")
    options.add_argument("--no-sandbox")
    options.add_argument("--disable-dev-shm-usage")
    options.set_capability("goog:loggingPrefs", {"browser": "ALL"})
    browser = webdriver.Chrome(options=options)
    wait = WebDriverWait(browser, 10, ignored_exceptions=(StaleElementReferenceException,))
    base = f"http://127.0.0.1:{server.server_port}"

    def load(page):
        browser.get(base + "/" + page + ".html")
        wait.until(lambda d: d.execute_script("return !!window.Alpine"))
        wait.until(lambda d: d.execute_script(
            "return [...document.querySelectorAll('form')].every(f => !!f._ajax_target)"))

    def form(target):
        return browser.find_element(By.CSS_SELECTOR,
                                    f'form[x-target\\.error^="{target}"]')

    def check_add_labels():
        for control_id, text in [("add-peer-public-key", "Peer public key"),
                                 ("add-module-kind", "Module to add")]:
            control = browser.find_element(By.ID, control_id)
            label = browser.find_element(By.CSS_SELECTOR, f'label[for="{control_id}"]')
            assert label.is_displayed() and label.text == text
            geometry = browser.execute_script("""
                const [control, label] = arguments;
                const group = control.parentElement;
                const submit = group.querySelector('input[type=submit]');
                const l = label.getBoundingClientRect();
                const c = control.getBoundingClientRect();
                const s = submit.getBoundingClientRect();
                return {display: getComputedStyle(group).display,
                    labelBottom: l.bottom, controlTop: c.top, submitTop: s.top,
                    controlBottom: c.bottom, submitBottom: s.bottom,
                    controlRight: c.right, submitLeft: s.left};
            """, control, label)
            assert browser.execute_script("""
                const [control, label] = arguments;
                const group = control.parentElement;
                const submit = group.querySelector('input[type=submit]');
                const l = label.getBoundingClientRect();
                const c = control.getBoundingClientRect();
                const s = submit.getBoundingClientRect();
                const ids = [...document.querySelectorAll('[id]')].map(e => e.id);
                return ids.length === new Set(ids).size
                    && control.labels.length === 1 && control.labels[0] === label
                    && label.control === control
                    && group.getAttribute('role') === 'group'
                    && group.children.length === 2
                    && label.parentElement === group.parentElement
                    && label.parentElement.tagName === 'FORM'
                    && label.nextElementSibling === group
                    && getComputedStyle(group).display === 'inline-flex'
                    && l.bottom <= c.top && l.width > 0 && l.height > 0
                    && Math.abs(c.top - s.top) <= 1
                    && Math.abs(c.bottom - s.bottom) <= 1
                    && Math.abs(s.left - c.right
                        - parseFloat(getComputedStyle(submit).marginLeft)) <= 1;
            """, control, label), (control_id, geometry)
            label.click()
            assert browser.switch_to.active_element == control

    def submit(target, outcome):
        server.outcome = outcome
        count = len(server.submissions)
        browser.execute_script("arguments[0].requestSubmit()", form(target))
        wait.until(lambda _: len(server.submissions) == count + 1)

    def text(target):
        return browser.find_element(By.ID, target).text

    def snapshot():
        return browser.execute_script(
            "return Object.fromEntries([...document.querySelectorAll("
            "'p[id^=\"error-response\"]')].map(e => [e.id,e.textContent]))")

    def error(target, second=False, extractor=None):
        before = snapshot()
        browser.execute_script("window.oldTarget = document.getElementById(arguments[0])", target)
        outcome = (400, "error-first.html")
        expected = "Wrong Password"
        if second:
            outcome, expected = (400, "error-second.html"), "InvalidData"
        if extractor:
            outcome, expected = (422, f"extract-{extractor}.html"), "Invalid Data"
        submit(target, outcome)
        wait.until(lambda _: text(target) == expected)
        after = snapshot()
        assert {k: v for k, v in after.items() if k != target} == {
            k: v for k, v in before.items() if k != target}
        assert browser.execute_script(
            "const ids=[...document.querySelectorAll('[id]')].map(e=>e.id);"
            "return ids.length === new Set(ids).size")
        if target != "error-response":
            assert browser.execute_script(
                "return window.oldTarget === document.getElementById(arguments[0])"
                " && oldTarget.getAttribute('x-merge') === 'update'", target)
            assert not browser.find_elements(By.ID, "error-response")
        else:
            assert not browser.execute_script(
                "return document.getElementById('error-response').hasAttribute('x-sync')")

    def navigate(target):
        submit(target, (303, None))
        wait.until(lambda d: d.current_url == base + "/done.html")
        assert text("done") == "Navigated"

    try:
        check_sensitive_values(browser, wait, base)
        load("login-temporary")
        login_form = form("error-response")
        login_form.find_element(By.NAME, "temporary").send_keys("incorrect")
        login_form.find_element(By.NAME, "password").send_keys("new-fixture-password")
        browser.execute_script("window.enrollmentForm = arguments[0]", login_form)
        for _ in range(2):
            browser.execute_script(
                "window.previousError = document.getElementById('error-response')")
            submit("error-response", (400, "temporary-error.html"))
            wait.until(lambda _: browser.execute_script(
                "return previousError !== document.getElementById('error-response')"))
            assert text("error-response") == "Wrong Password"
            assert browser.current_url == base + "/login-temporary.html"
            assert browser.execute_script(
                "return enrollmentForm === document.querySelector('form')")
            assert login_form.find_element(By.NAME, "temporary").get_attribute("value") == "incorrect"
            assert login_form.find_element(By.NAME, "password").get_attribute("value") == "new-fixture-password"
            assert login_form.find_element(By.TAG_NAME, "button").is_enabled()
        print("PASS: temporary credential errors replace prior targets without navigation")

        check_generated_mnemonic(browser, wait, server, load)
        for page, field in [("login", "password"), ("unlock", "mnemonic")]:
            load(page)
            form("error-response").find_element(By.NAME, field).send_keys("fixture-only")
            error("error-response")
            error("error-response", second=True)
            navigate("error-response")
        print("PASS: login/unlock repeated distinct errors and away navigation")

        create, join = "error-response-form-create", "error-response-form-join"
        load("init")
        form(join).find_element(By.NAME, "invite").send_keys("fixture-invite")
        for target, second in [(create, False), (join, False), (create, True), (join, True)]:
            error(target, second)
        assert form(join).find_element(By.NAME, "invite").get_attribute("value") == "fixture-invite"
        navigate(join)
        load("init")
        navigate(create)
        print("PASS: create/join isolation, retained invite, repeated errors, navigation")

        load("module")
        check_add_labels()
        add, remove, module, value, rpc = [
            "error-response-form-" + suffix for suffix in
            ["add", "remove", "add-module", "set-value", "call-rpc"]]
        form(add).find_element(By.NAME, "peer_pubkey").send_keys("fixture-peer")
        form(remove).find_element(By.NAME, "peer_pubkey").send_keys("fixture-peer")
        Select(form(module).find_element(By.NAME, "module_kind")).select_by_index(1)
        Select(form(value).find_element(By.NAME, "name")).select_by_value("text")
        wait.until(lambda _: form(value).find_elements(By.NAME, "value"))
        input_value = form(value).find_element(By.NAME, "value")
        input_value.clear()
        input_value.send_keys("keep this text")
        Select(form(rpc).find_element(By.NAME, "name")).select_by_index(1)
        form(rpc).find_element(By.NAME, "args").send_keys('{"keep": true}')
        for second in [False, True]:
            for target in [add, remove, module, value, rpc]:
                error(target, second)
        assert input_value.get_attribute("value") == "keep this text"
        assert form(value).find_element(By.NAME, "name").get_attribute("value") == "text"
        assert form(rpc).find_element(By.NAME, "args").get_attribute("value") == '{"keep": true}'

        # Missing required submitted fields produce the exported real extractor errors.
        for target, name, route in [(value, "value", "set"), (rpc, "args", "rpc")]:
            control = form(target).find_element(By.NAME, name)
            browser.execute_script("arguments[0].disabled = true", control)
            error(target, extractor=route)
            assert name not in server.submissions[-1][1]
            browser.execute_script("arguments[0].disabled = false", control)
            error(target)
        Select(form(value).find_element(By.NAME, "name")).select_by_value("choice")
        wait.until(lambda _: form(value).find_elements(By.CSS_SELECTOR, 'select[name="value"]'))
        choice = form(value).find_element(By.NAME, "value")
        assert not browser.execute_script("return arguments[0].checkValidity()", choice)
        Select(choice).select_by_value("two")
        error(value, second=True)
        assert form(value).find_element(By.NAME, "value").get_attribute("value") == "two"
        print("PASS: five module forms, alternating errors, extractor fixtures, "
              "unique IDs, preserved text/selection/textarea and cross-form isolation")

        for field, payload, fixture in [
            ("text", "999", "setter-rate.html"),
            ("password", "SENSITIVE_SENTINEL", "setter-sensitive.html"),
            ("text", "VALUE_SENTINEL", "setter-unknown.html"),
            ("password", "SENSITIVE_SENTINEL", "setter-sensitive.html"),
        ]:
            Select(form(value).find_element(By.NAME, "name")).select_by_value(field)
            wait.until(lambda _: form(value).find_elements(By.CSS_SELECTOR, 'input[name="value"]'))
            control = form(value).find_element(By.NAME, "value")
            control.send_keys(payload)
            for _ in range(2):
                before = snapshot()
                browser.execute_script(
                    "window.oldTarget = document.getElementById(arguments[0]);"
                    "window.oldValue = arguments[1]; window.setterMerged = false;"
                    "oldTarget.addEventListener('ajax:merged', () => {"
                    "window.setterMerged = true}, {once: true})", value, control)
                submit(value, (400, fixture))
                wait.until(lambda d: d.execute_script("return window.setterMerged"))
                wait.until(lambda _: "Check the selected field" in text(value))
                assert control.get_attribute("value") == payload
                assert control.get_attribute("type") == (
                    "password" if field == "password" else "text")
                assert form(value).find_element(By.NAME, "name").get_attribute("value") == field
                assert browser.execute_script(
                    "return oldTarget === document.getElementById(arguments[0])"
                    " && oldValue.isConnected", value)
                assert {k: v for k, v in snapshot().items() if k != value} == {
                    k: v for k, v in before.items() if k != value}
                link = browser.find_element(By.CSS_SELECTOR, f"#{value} a")
                assert link.get_attribute("href") == base + "/ui/module/7"
                assert payload not in browser.find_element(By.ID, value).get_attribute("innerHTML")
                assert server.submissions[-1][0] == "/ui/module/7/set_ui_value"
                error(rpc, second=True)
        print("PASS: production setter error responses, repeated alternating fields, "
              "retained inputs and masked password, safe retry link, isolated RPC feedback")

        for payload, filename, message in [
            ("invalid JSON", "rpc-invalid.html", "Enter valid JSON arguments"),
            ('{"keep": true}', "rpc-failed.html", "Could not call this RPC"),
        ]:
            args = form(rpc).find_element(By.NAME, "args")
            args.clear()
            args.send_keys(payload)
            submit(rpc, (400, filename))
            wait.until(lambda _: message in text(rpc))
            assert args.get_attribute("value") == payload
            assert browser.find_element(By.CSS_SELECTOR, f"#{rpc} a").get_attribute(
                "href") == base + "/ui/module/7"
        print("PASS: production RPC failures merge inline and retain arguments")

        for filename, message in [("confirm.html", "Verification failed"),
                                  ("confirm-again.html", "Verification failed again")]:
            browser.execute_script("window.oldForm = document.getElementById('add-peer-form')")
            submit(add, (200, filename))
            wait.until(lambda _: text(add) == message)
            assert browser.execute_script(
                "return !oldForm.isConnected && oldForm !== document.getElementById('add-peer-form')")
            check_add_labels()
            force = form(add).find_element(By.NAME, "force_add")
            assert not force.is_selected()
            assert form(add).find_element(By.NAME, "peer_pubkey").get_attribute("value") != "fixture-peer"
            force.click()
            error(add)
            assert server.submissions[-1][1]["force_add"] == ["true"]
            error(add, second=True)
            assert force.is_selected()
            error(remove)
        navigate(add)
        print("PASS: Start/error/Confirm/force errors/reconfirm, actual form replacement, navigation")
        print("PASS: visible associated add labels, unique IDs, label focus and "
              "Pico joined-group layout in Start/Confirm/reconfirm")

        for target in [value, rpc]:
            load("module")
            field = Select(form(target).find_element(By.NAME, "name"))
            if target == value:
                field.select_by_value("choice")
                wait.until(lambda _: form(value).find_elements(By.CSS_SELECTOR, 'select[name="value"]'))
                Select(form(value).find_element(By.NAME, "value")).select_by_value("two")
            else:
                field.select_by_index(1)
            navigate(target)
        print("PASS: generic redirects retain top-level navigation")

        # A native failure response contains an actionable module-only retry link.
        load("module")
        Select(form(value).find_element(By.NAME, "name")).select_by_value("password")
        wait.until(lambda _: form(value).find_elements(By.CSS_SELECTOR, 'input[type="password"]'))
        form(value).find_element(By.NAME, "value").send_keys("SENSITIVE_SENTINEL")
        server.outcome = (400, "setter-sensitive.html")
        browser.execute_cdp_cmd("Emulation.setScriptExecutionDisabled", {"value": True})
        form(value).find_element(By.CSS_SELECTOR, 'input[type="submit"]').click()
        wait.until(lambda _: bool(browser.find_elements(By.ID, "error-response")))
        assert "Check the selected field" in text("error-response")
        assert server.submissions[-1][0] == "/ui/module/7/set_ui_value"
        assert "SENSITIVE_SENTINEL" not in browser.page_source
        retry = browser.find_element(By.CSS_SELECTOR, "#error-response a")
        assert retry.get_attribute("href") == base + "/ui/module/7"
        retry.click()
        wait.until(lambda _: browser.current_url == base + "/ui/module/7")
        retry_form = form(value)
        assert retry_form.is_displayed()
        assert retry_form.get_attribute("method") == "post"
        assert retry_form.get_attribute("action") == base + "/ui/module/7/set_ui_value"
        print("PASS: native setter failure has safe module retry navigation")

        # Native submission with JavaScript disabled still posts, without AJAX merging.
        browser.execute_cdp_cmd("Emulation.setScriptExecutionDisabled", {"value": True})
        browser.get(base + "/login-temporary.html")
        server.outcome = (400, "temporary-error.html")
        form("error-response").find_element(By.NAME, "temporary").send_keys("incorrect")
        form("error-response").find_element(By.NAME, "password").send_keys("new-fixture-password")
        form("error-response").find_element(By.TAG_NAME, "button").click()
        wait.until(lambda _: browser.current_url == base + "/ui/login")
        assert text("error-response") == "Wrong Password"
        assert not browser.find_elements(By.TAG_NAME, "form")
        print("PASS: native temporary mismatch displays the existing error fragment")

        browser.get(base + "/init.html")
        server.outcome = (400, "error-second.html")
        form(create).find_element(By.CSS_SELECTOR, 'button[type="submit"]').click()
        wait.until(lambda _: bool(browser.find_elements(By.ID, "error-response")))
        assert text("error-response") == "InvalidData"
        print("PASS: native HTTP form error response remains a full-page response")

        browser.get(base + "/module.html")
        native_rpc = form(rpc)
        count = len(server.submissions)
        native_rpc.find_element(By.CSS_SELECTOR, '[type="submit"]').click()
        assert len(server.submissions) == count
        assert native_rpc.find_element(By.NAME, "name").get_attribute("value") == ""
        Select(native_rpc.find_element(By.NAME, "name")).select_by_index(1)
        native_rpc.find_element(By.NAME, "args").send_keys('{"native": true}')
        native_rpc.find_element(By.CSS_SELECTOR, '[type="submit"]').click()
        wait.until(lambda _: len(server.submissions) == count + 1)
        wait.until(lambda _: bool(browser.find_elements(By.ID, "error-response")))
        assert server.submissions[-1][1] == {"name": ["sample"], "args": ['{"native": true}']}
        print("PASS: native RPC required selection and textarea submission")
    except Exception:
        print("Browser fixture failed; markup and console omitted to avoid exposing mnemonics.")
        raise
    finally:
        browser.quit()
        server.shutdown()
        server.server_close()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="bfte-form-errors-") as directory:
        run(directory)
