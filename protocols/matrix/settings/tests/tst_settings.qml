import QtQuick
import QtTest

import ".."

TestCase {
    id: test
    name: "MatrixSettings"
    when: windowShown
    width: 900
    height: 1000
    visible: true

    property var bridge
    property var app

    // Stands in for Basecamp's `logos`, with the adapter behind it.
    Component {
        id: bridges
        QtObject {
            signal moduleEventReceived(string module, string event, var data)
            signal intentRequested(string requestId, string intent, var params, string requesterName)
            property var settings
            property var refusal: null
            property bool dead: false
            property var calls: []
            property var responses: []
            property var requests: []
            function onModuleEvent(module, event) { return true }
            function callModuleAsync(module, method, args, done, timeout) {
                if (method !== "settings")
                    calls.push([method].concat(args))
                if (dead)
                    return done('{"error":"timeout"}')
                var reply = method !== "settings" && refusal ? { error: { code: "invalid", message: refusal } }
                          : { ok: method === "settings" ? settings : null }
                done(JSON.stringify(JSON.stringify(reply)))
            }
            function request(intent, params, done) { requests.push({ intent: intent, params: params, done: done }) }
            function respond(id, ok, data, error) { responses.push([id, ok, data, error]) }
            function now(settings) {
                this.settings = settings
                moduleEventReceived("hurdling_cats_matrix_module", "settings_changed", null)
            }
        }
    }
    Component { id: apps; Main {} }

    function none(login, more) {
        return Object.assign({ account: null, login: login || { step: "server" }, busy: null, error: null, key_in: "keyring" }, more)
    }

    function some(account, more) {
        return none(null, Object.assign({ account: Object.assign({
            id: "@me:example.org", name: null, state: { type: "online" }, open: true, homeserver: "https://example.org/",
            device: "DEV", method: "password", verified: true, recovery: "done" }, account) }, more))
    }

    function start(settings) {
        bridge = createTemporaryObject(bridges, test, { settings: settings })
        app = createTemporaryObject(apps, test, { bridge: bridge, width: test.width, height: test.height })
        waitForRendering(app)
    }

    function shown(name, item) {
        item = item || app
        if (!item.visible)
            return null
        if (item.objectName === name)
            return item
        // A notice's buttons and a page's contents are not all children in the visual tree's first level.
        for (const child of item.children || []) {
            const found = shown(name, child)
            if (found)
                return found
        }
        return null
    }

    function press(name) {
        const button = shown(name)
        verify(button, name)
        verify(button.enabled, name + " is disabled")
        button.clicked()
        wait(0)
    }

    function test_password_login() {
        start(none())
        shown("address").text = " @me:example.org "
        press("discover")
        compare(bridge.calls.pop(), ["discover", "@me:example.org"])
        bridge.now(none({ step: "ready", homeserver: "https://example.org/", method: "password", user: "me" }))
        compare(shown("user").text, "me")
        verify(!shown("login").enabled)
        compare(shown("password").textInput.echoMode, TextInput.Password)
        shown("password").text = "hunter2"
        press("login")
        compare(bridge.calls.pop(), ["login_password", "me", "hunter2"])
        compare(shown("password").text, "")
        // Typing survives news.
        shown("user").text = "you"
        bridge.now(none({ step: "ready", homeserver: "https://example.org/", method: "password", user: "me" }, { error: "Wrong." }))
        compare(shown("user").text, "you")
        compare(shown("error").message, "Wrong.")
    }

    function test_browser_login() {
        start(none({ step: "ready", homeserver: "https://example.org/", method: "oauth", user: "" }))
        press("loginOauth")
        compare(bridge.calls.pop(), ["login_oauth"])
        bridge.now(none({ step: "approve", homeserver: "https://example.org/", url: "https://example.org/d?c=AB", code: "AB", expires_ms: 0 }, { busy: "logging_in" }))
        compare(shown("url").text, "https://example.org/d?c=AB")
        compare(shown("code").text, "AB")
        verify(shown("busy"))
        press("cancelLogin")
        compare(bridge.calls.pop(), ["cancel_login"])
    }

    function test_recovery_key_is_asked_only_when_needed() {
        start(some())
        verify(!shown("recoveryKey"))
        bridge.now(some({ verified: false, recovery: "needed" }))
        shown("recoveryKey").text = "EsTc"
        press("recover")
        compare(bridge.calls.pop(), ["recover", "EsTc"])
        compare(shown("recoveryKey").text, "")
    }

    function test_a_key_in_a_file_is_said() {
        start(some({}, { key_in: "file" }))
        verify(shown("keyInFile"))
        verify(!shown("keyInKeyring"))
        bridge.now(some())
        verify(!shown("keyInFile"))
        verify(shown("keyInKeyring"))
    }

    function test_log_out_asks_first() {
        start(some())
        press("logOut")
        compare(bridge.calls.length, 0)
        press("confirmLogOut")
        compare(bridge.calls.pop(), ["log_out", false])
    }

    function test_an_account_that_cannot_open() {
        start(some({ open: false, state: { type: "attention", value: "The system keyring is locked." } }))
        verify(shown("why").text.indexOf("keyring is locked") > 0)
        press("remove")
        compare(bridge.calls.length, 0)
        press("remove")
        compare(bridge.calls.pop(), ["log_out", true])
        press("retry")
        compare(bridge.calls.pop(), ["retry"])
    }

    function test_connecting() {
        start(some())
        press("register")
        compare(bridge.requests[0].intent, "chat.adapter.register")
        compare(bridge.requests[0].params, { module: "hurdling_cats_matrix_module" })
        bridge.requests[0].done({ ok: false, error: "cancelled" })
        compare(shown("connected").text, "Not connected: you cancelled.")
    }

    function test_a_request_for_an_account_is_answered_once_logged_in() {
        start(none())
        bridge.intentRequested("r1", "chat.account.add", {}, "Hurdling Cats")
        verify(shown("adding"))
        compare(bridge.responses.length, 0)
        bridge.now(some())
        compare(bridge.responses, [["r1", true, { module: "hurdling_cats_matrix_module" }, ""]])
        bridge.now(some())
        compare(bridge.responses.length, 1)
    }

    function test_a_request_when_there_is_an_account_waits_for_the_person() {
        start(some())
        bridge.intentRequested("r1", "chat.account.add", {}, "")
        bridge.now(some())
        compare(bridge.responses.length, 0)
        bridge.intentRequested("r2", "chat.account.add", {}, "")
        compare(bridge.responses, [["r1", false, null, "cancelled"]])
        press("useAccount")
        compare(bridge.responses[1], ["r2", true, { module: "hurdling_cats_matrix_module" }, ""])
    }

    function test_refusals_and_silence_show() {
        start(none())
        bridge.refusal = "Enter a <b>Matrix</b> id\u202e."
        shown("address").text = "x"
        press("discover")
        compare(shown("error").message, "Enter a <b>Matrix</b> id .")
        compare(shown("error").messageItem.textFormat, Text.PlainText)
        bridge.dead = true
        app.refresh()
        compare(shown("error").message, "The Matrix adapter is not answering.")
    }

    function test_every_screen_fits_a_phone() {
        start(none())
        app.width = 360
        for (const s of [none(), none({ step: "ready", homeserver: "https://example.org/", method: "password", user: "" }),
                         none({ step: "ready", homeserver: "https://example.org/", method: "oauth", user: "" }),
                         none({ step: "approve", homeserver: "h", url: "https://example.org/" + "x".repeat(200), code: "AB", expires_ms: 0 }),
                         some({ verified: false, recovery: "needed" }, { key_in: "file" })]) {
            bridge.now(s)
            waitForRendering(app)
            wide(app)
        }
    }

    function wide(item) {
        if (!item.visible)
            return
        if (item.objectName !== "" && item !== app)
            verify(item.mapToItem(app, item.width, 0).x <= app.width + 1, item.objectName + " is cut off")
        for (const child of item.children || [])
            wide(child)
    }
}
