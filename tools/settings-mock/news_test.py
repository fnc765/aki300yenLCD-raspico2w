"""Exercise source selection against the local mock, without device writes."""
from pathlib import Path
import json
import os
import sys
from playwright.sync_api import sync_playwright, expect

url = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8097/"
out = Path(".local/news-repair/web")
out.mkdir(parents=True, exist_ok=True)

with sync_playwright() as p:
    options = {"headless": True}
    if os.environ.get("NEWS_TEST_BROWSER"):
        options["channel"] = os.environ["NEWS_TEST_BROWSER"]
    browser = p.chromium.launch(**options)
    page = browser.new_page(viewport={"width": 1366, "height": 1100})
    errors = []
    writes = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.on("request", lambda request: writes.append(request.post_data) if request.url.endswith('/api/settings') and request.method == 'POST' else None)
    page.goto(url)
    page.wait_for_load_state("networkidle")
    expect(page.locator("#m-news")).to_be_checked()
    expect(page.locator("#btn-save")).to_be_disabled()
    expect(page.locator("#wrap-news")).to_be_visible()
    expect(page.locator("#wrap-url")).to_be_hidden()
    expect(page.locator("#wrap-local")).to_be_hidden()

    def save_and_expect(news, local):
        with page.expect_response(lambda r: r.url.endswith("/api/settings") and r.request.method == "POST") as result:
            page.locator("#btn-save").click()
            if page.locator("#dlg-code").is_visible():
                page.locator("#code-input").fill("123456")
                page.locator("#code-form button[type=submit]").click()
        assert result.value.status == 200, result.value.text()
        page.wait_for_function("([news, local]) => loaded && loaded.news === news && loaded.local_message === local", arg=[news, local])
        expect(page.locator("#save-msg")).to_have_text("変更はありません")
        expect(page.locator("#btn-save")).to_be_disabled()
        settings = page.request.get(url + "api/settings").json()
        assert settings["news"] == news and settings["local_message"] == local, settings
        return settings

    def choose_source(id):
        page.locator(f"label:has(#{id})").click()
        expect(page.locator("#" + id)).to_be_checked()

    # A single save must preserve v0.6.4 features and persist arbitrary topics.
    custom = "KiCad\n宇宙\nC#"
    page.locator("#f-rotate").select_option("180")
    page.locator("#f-power_display").select_option("graph")
    page.locator("#f-power_minutes").select_option("1440")
    page.locator("#f-news_topics").fill(custom)
    transient = {"remaining": 1}
    def fail_first_read(route):
        if route.request.method == 'GET' and transient['remaining']:
            transient['remaining'] -= 1
            route.abort('connectionrefused')
        else:
            route.continue_()
    page.route('**/api/settings', fail_first_read)
    writes_before = len(writes)
    saved = save_and_expect(True, False)
    assert transient['remaining'] == 0 and len(writes) == writes_before + 1
    page.unroute('**/api/settings', fail_first_read)
    assert saved["rotate"] == 180 and saved["power_display"] == "graph" and saved["power_minutes"] == 1440
    assert saved["news_topics"] == "KiCad|宇宙|C#"
    page.reload()
    page.wait_for_load_state("networkidle")
    expect(page.locator("#f-news_topics")).to_have_value(custom)
    expect(page.locator("#f-rotate")).to_have_value("180")
    expect(page.locator("#f-power_display")).to_have_value("graph")
    page.screenshot(path=str(out / "news-desktop.png"), full_page=True)

    # Oversized lists are rejected in the UI before making a write.
    before = len(writes)
    page.locator("#f-news_topics").fill("1\n2\n3\n4\n5\n6")
    page.locator("#btn-save").click()
    expect(page.get_by_text("トピックは最大5件です (1行に1件)", exact=True)).to_be_visible()
    assert len(writes) == before
    page.locator("#f-news_topics").fill("電" * 27)
    assert "80バイト" in page.evaluate("validate(current())")
    page.locator("#f-news_topics").fill("")
    saved = save_and_expect(True, False)
    assert saved["news_topics"] == "VRChat|電子工作|AI|アイマス|FF14"
    page.locator("#f-news_topics").fill(custom)
    save_and_expect(True, False)

    choose_source("m-local")
    page.locator("#f-message").fill("固定文字の検証")
    save_and_expect(True, True)
    # Switching from local with latent news=1 must explicitly disable news for URL mode.
    choose_source("m-url")
    save_and_expect(False, False)
    choose_source("m-news")
    save_and_expect(True, False)
    expect(page.locator("#f-news_topics")).to_have_value(custom)
    expect(page.locator("#f-rotate")).to_have_value("180")
    expect(page.locator("#f-power_display")).to_have_value("graph")
    # News mode must not require the hidden custom URL to validate.
    choose_source("m-url")
    page.locator("#f-message_url").fill("")
    choose_source("m-news")
    assert page.evaluate("validate(current())") == ""
    expect(page.locator("#btn-save")).to_be_disabled()
    page.set_viewport_size({"width": 390, "height": 844})
    page.locator("#panel-message").scroll_into_view_if_needed()
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth"), "horizontal overflow"
    page.screenshot(path=str(out / "news-mobile.png"), full_page=True)
    assert not errors, errors
    browser.close()
    print(json.dumps({"ok": True, "source_transitions": 3, "arbitrary_topics": True, "legacy_rotation_power": True, "transient_read_recovery_single_write": True, "bounds_and_reset": True, "screenshots": 2, "js_errors": errors}, ensure_ascii=False))
