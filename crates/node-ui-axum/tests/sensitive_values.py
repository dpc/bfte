"""Synthetic presentation checks using production markup, CSS, and Alpine.

These checks concern visual concealment only: the value remains in HTML/DOM.
Run through form_errors.py; no live node or credentials are used.
"""

from selenium.webdriver.common.by import By


def check_sensitive_values(browser, wait, base):
    def code(name):
        return browser.find_element(
            By.XPATH, f'//tr[td[1][text()="{name}"]]/td[2]/code'
            if name != "sensitive_sample" else
            '//tr[td[1][text()="sensitive_sample"]]/td[2]/div/code')

    def concealed():
        secret = code("sensitive_sample")
        assert secret.get_attribute("textContent") == "SYNTHETIC_CONCEALED_VALUE"
        assert not secret.is_displayed()
        assert browser.execute_script(
            "return getComputedStyle(arguments[0]).display", secret) == "none"
        ordinary = code("text")
        assert ordinary.is_displayed() and ordinary.text == "initial"
        empty = code("password")
        assert empty.get_attribute("textContent") == ""
        for element in [ordinary, empty]:
            assert element.get_dom_attribute("style") is None
            assert element.get_dom_attribute("x-show") is None
            assert browser.execute_script(
                "return getComputedStyle(arguments[0]).display", element) != "none"

    browser.execute_cdp_cmd("Emulation.setScriptExecutionDisabled", {"value": True})
    try:
        browser.get(base + "/module.html")
        concealed()
        assert code("sensitive_sample").get_dom_attribute("style") == "display: none;"
    finally:
        browser.execute_cdp_cmd("Emulation.setScriptExecutionDisabled", {"value": False})

    browser.execute_cdp_cmd("Network.enable", {})
    browser.execute_cdp_cmd("Network.setBlockedURLs", {"urls": ["*alpinejs-*.js"]})
    try:
        browser.get(base + "/module.html")
        concealed()
        assert browser.execute_script("return typeof window.Alpine") == "undefined"
    finally:
        browser.execute_cdp_cmd("Network.setBlockedURLs", {"urls": []})
        browser.execute_cdp_cmd("Network.disable", {})

    browser.get(base + "/module.html")
    wait.until(lambda _: browser.execute_script(
        "return !!document.querySelector('[x-show=\"revealed\"]').parentElement._x_dataStack"))
    concealed()
    show = browser.find_element(By.CSS_SELECTOR, '[x-show="!revealed"]')
    assert show.is_displayed() and show.text == "Show"
    show.click()
    wait.until(lambda _: code("sensitive_sample").is_displayed())
    assert code("sensitive_sample").text == "SYNTHETIC_CONCEALED_VALUE"
    assert not show.is_displayed()
    assert code("sensitive_sample").get_dom_attribute("style") is None
    assert code("text").is_displayed() and code("text").text == "initial"
    assert code("password").get_dom_attribute("style") is None
    print("PASS: sensitive value concealed with JS disabled, Alpine blocked, and "
          "after initialization; Show reveals; ordinary/empty unchanged (DOM retained)")
