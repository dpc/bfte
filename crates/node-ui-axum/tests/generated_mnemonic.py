"""Generated mnemonic browser cases, run by form_errors.py.

Uses only the unbound, ephemeral mnemonic from the production-rendered fixture.
Never prints it, writes screenshots, or submits to a node.
"""

from selenium.webdriver.common.by import By
from selenium.webdriver.common.action_chains import ActionChains
from selenium.webdriver.common.keys import Keys


def check_generated_mnemonic(browser, wait, server, load):
    def element(selector):
        return browser.find_element(By.CSS_SELECTOR, selector)

    def status():
        return element("#mnemonic-copy-status").text

    def input_field():
        return element('[name="mnemonic"]')

    def unlock():
        return element('form [type="submit"]')

    def prepare(mode):
        load("unlock")
        browser.execute_script("""
            window.copyAttempts = [];
            Object.defineProperty(navigator, 'clipboard', {
                configurable: true,
                value: arguments[0] === 'missing' ? undefined : {
                    writeText(value) {
                        return new Promise((resolve, reject) => {
                            copyAttempts.push({value, resolve, reject});
                        });
                    }
                }
            });
        """, mode)

    def generate():
        element("[data-random-mnemonic]").click()
        assert input_field().get_attribute("type") == "password"
        assert not unlock().is_enabled()

    def settle(success, index=0):
        browser.execute_script("""
            const attempt = copyAttempts[arguments[1]];
            if (arguments[0]) attempt.resolve();
            else attempt.reject(new Error('fixture clipboard unavailable'));
        """, success, index)

    def blocked():
        count = len(server.submissions)
        ActionChains(browser).move_to_element(unlock()).click().perform()
        input_field().send_keys(Keys.ENTER)
        browser.execute_script("document.querySelector('form').requestSubmit()")
        browser.execute_async_script("setTimeout(arguments[0], 150)")
        assert len(server.submissions) == count
        assert not unlock().is_enabled()

    def submit():
        count = len(server.submissions)
        server.outcome = (400, "error-first.html")
        browser.execute_script("""
            window.mnemonicRequestDone = false;
            document.querySelector('form').addEventListener('ajax:after', () => {
                window.mnemonicRequestDone = true;
            }, {once: true});
        """)
        unlock().click()
        wait.until(lambda _: len(server.submissions) == count + 1)
        wait.until(lambda _: browser.execute_script("return window.mnemonicRequestDone"))
        assert element("#error-response").text == "Wrong Password"
        assert server.submissions[-1][1]["mnemonic"] == [
            input_field().get_attribute("value")]

    def reveal_and_confirm():
        expected = input_field().get_attribute("value")
        assert not element("#mnemonic-saved").is_displayed()
        element("#mnemonic-reveal").click()
        assert input_field().get_attribute("type") == "text"
        assert input_field().get_attribute("value") == expected
        assert element("#mnemonic-reveal").get_attribute("aria-expanded") == "true"
        assert not unlock().is_enabled()
        input_field().send_keys(Keys.CONTROL, "a")
        assert browser.execute_script("""
            const input = document.querySelector('[name="mnemonic"]');
            return input.selectionStart === 0 && input.selectionEnd === input.value.length;
        """)
        element("#mnemonic-saved").click()
        assert input_field().get_attribute("type") == "password"
        assert unlock().is_enabled()
        assert input_field().get_attribute("value") == expected
        assert "Manual backup confirmed" in status()
        assert browser.switch_to.active_element == unlock()

    for width in [390, 1280]:
        browser.set_window_size(width, 800)
        load("unlock-recorded")
        assert "existing peer secret mnemonic" in element("section header").text
        assert not browser.find_elements(By.CSS_SELECTOR, "[data-random-mnemonic], #mnemonic-backup")
        assert input_field().get_attribute("type") == "password"
        input_field().send_keys("fixture-existing-secret", Keys.TAB)
        assert browser.switch_to.active_element == unlock()
        submit()
    print("PASS: recorded identity asks for the existing mnemonic without generation")

    for mode in ["missing", "reject"]:
        prepare(mode)
        generate()
        if mode == "reject":
            settle(False)
        wait.until(lambda _: "Could not copy" in status())
        assert "Copied" not in status()
        assert "somewhere safe" in element("#mnemonic-backup").text
        assert "not a durable backup" in element("#mnemonic-backup").text
        blocked()
        reveal_and_confirm()
        submit()
    print("PASS: missing/rejected clipboard, guarded Unlock/Enter, same-value manual backup")

    prepare("delayed")
    generate()
    assert "Copying" in status()
    blocked()
    settle(True)
    wait.until(lambda _: status().startswith("Copied."))
    assert "not a durable backup" in status()
    assert unlock().is_enabled()
    assert browser.execute_script("""
        return copyAttempts[0].value === document.querySelector('[name="mnemonic"]').value;
    """)
    submit()
    print("PASS: pending copy guarded; successful copy and submission match")

    # A manual backup completion wins over either outcome of the pending copy.
    for success in [False, True]:
        prepare("delayed")
        generate()
        reveal_and_confirm()
        settle(success)
        assert "Manual backup confirmed" in status()
        assert unlock().is_enabled()
        submit()

    # Typing an existing secret must invalidate pending work, even if an older
    # operation settles after another Generate click.
    for success in [False, True]:
        prepare("delayed")
        input_field().send_keys("fixture-existing-secret")
        submit()
        generate()
        input_field().clear()
        input_field().send_keys("fixture-manually-entered-secret")
        assert unlock().is_enabled()
        settle(success)
        assert input_field().get_attribute("value") == "fixture-manually-entered-secret"
        assert input_field().get_attribute("type") == "password"
        assert status() == ""
        assert not element("#mnemonic-backup").is_displayed()
        submit()
        generate()
        assert "Copying" in status()
        settle(not success, 0)
        assert "Copying" in status()
        blocked()
        settle(True, 1)
        wait.until(lambda _: status().startswith("Copied."))
        submit()

    prepare("reject")
    generate()
    settle(False)
    wait.until(lambda _: "Could not copy" in status())
    input_field().clear()
    input_field().send_keys("fixture-existing-after-failure")
    assert unlock().is_enabled()
    submit()
    print("PASS: manual entry before/after failure and stale clipboard outcomes preserve later state")

    # Two outstanding copies must not let the older completion approve the newer
    # attempt. Returning to the generated text after manual edits stays guarded.
    prepare("delayed")
    generate()
    generate()
    settle(True, 0)
    assert "Copying" in status()
    blocked()
    settle(False, 1)
    wait.until(lambda _: "Could not copy" in status())
    browser.execute_script("""
        const input = document.querySelector('[name="mnemonic"]');
        input.value = 'fixture-other';
        input.dispatchEvent(new Event('input', {bubbles: true}));
        input.value = document.querySelector('[data-random-mnemonic]').dataset.randomMnemonic;
        input.dispatchEvent(new Event('input', {bubbles: true}));
    """)
    blocked()
    reveal_and_confirm()
    submit()
    logs = browser.get_log("browser")
    assert not [entry for entry in logs
                if entry["level"] == "SEVERE" and entry["source"] == "javascript"]
    mnemonic = element("[data-random-mnemonic]").get_attribute("data-random-mnemonic")
    assert all(mnemonic not in entry["message"] for entry in logs)
    print("PASS: overlapping attempts and edited/restored generated mnemonic remain guarded")

    prepare("delayed")
    generate()
    generate()
    settle(True, 1)
    wait.until(lambda _: status().startswith("Copied."))
    settle(False, 0)
    assert status().startswith("Copied.")
    assert unlock().is_enabled()

    # Exercise the same guards without Alpine AJAX handling submission.
    prepare("missing")
    browser.execute_script("document.querySelector('form').setAttribute('noajax', '')")
    generate()
    blocked()
    reveal_and_confirm()
    expected = input_field().get_attribute("value")
    count = len(server.submissions)
    unlock().click()
    wait.until(lambda _: len(server.submissions) == count + 1)
    wait.until(lambda _: browser.execute_script(
        "return !document.querySelector('[name=\"mnemonic\"]')"))
    assert server.submissions[-1][1]["mnemonic"] == [expected]
    print("PASS: native submit guards and manual fallback; newer copy completion wins")

    for width in [375, 1280]:
        browser.set_window_size(width, 900)
        prepare("missing")
        generate()
        element("#mnemonic-reveal").click()
        assert browser.execute_script("""
            return [...document.querySelectorAll('#mnemonic-backup button')].every(button => {
                const rect = button.getBoundingClientRect();
                return rect.left >= 0 && rect.right <= innerWidth
                    && button.scrollWidth <= button.clientWidth;
            });
        """)
    print("PASS: manual backup controls fit narrow and wide Chromium viewports")
