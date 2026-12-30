import QtQuick
import QtTest

import ".."

TestCase {
    id: test
    name: "FreenetSettings"
    when: windowShown
    width: 900
    height: 1200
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
                moduleEventReceived("hurdling_cats_freenet_module", "settings_changed", null)
            }
        }
    }
    Component { id: apps; Main {} }

    function some(more) {
        return Object.assign({ state: { type: "online" }, open: true, node: "127.0.0.1:7509", own_node: null, nickname: "Member", key_in: "keyring",
                               outdated: false, rooms: 0, in_hub: false }, more)
    }

    function shut(state) {
        return some({ state: state, open: false, node: "", nickname: "", key_in: null })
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

    function own(state, node) {
        return some({ state: { type: state }, node: "", own_node: Object.assign({ state: "running", address: null, peers: null, problem: null }, node) })
    }

    function test_the_node_that_comes_with_it() {
        start(own("connecting", { state: "stopped" }))
        verify(!shown("noNode"))
        compare(shown("node").text, "")
        verify(!shown("save").enabled)
        compare(shown("state").text, "Starts when Hurdling Cats shows your rooms")
        bridge.now(own("connecting", { peers: 0 }))
        compare(shown("state").text, "Connecting…")
        bridge.now(own("online", { peers: 3 }))
        compare(shown("state").text, "Connected to Freenet")
        bridge.now(own("offline", { state: "starting", problem: "No way\u202e in." }))
        compare(shown("state").text, "No connection")
        compare(shown("noNode").title, "Freenet can't connect")
        verify(shown("noNode").message.startsWith("No way  in."))
    }

    function test_another_node() {
        start(some({ state: { type: "offline", value: "No Freenet node answers at 127.0.0.1:7509." } }))
        verify(shown("noNode").title.includes("127.0.0.1:7509"))
        verify(shown("noNode").message.includes("clear its address"))
        shown("node").text = ""
        press("save")
        compare(bridge.calls, [["set_node", ""]])
        compare(shown("state").text, "No connection")
        bridge.now(some())
        verify(!shown("noNode"))
        compare(shown("state").text, "Connected to your node")
    }

    function test_connecting() {
        start(some())
        press("register")
        compare(bridge.requests[0].intent, "chat.adapter.register")
        compare(bridge.requests[0].params, { module: "hurdling_cats_freenet_module" })
        bridge.requests[0].done({ ok: false, error: "cancelled" })
        compare(shown("connected").text, "Not connected: you cancelled.")
        bridge.now(some({ in_hub: true }))
        verify(!shown("register"))
        verify(shown("connected").text.startsWith("Hurdling Cats shows your River rooms."))
    }

    function test_only_what_changed_is_saved_and_typing_is_kept() {
        start(some())
        compare(shown("nickname").text, "Member")
        verify(!shown("save").enabled)
        shown("nickname").text = "Leela "
        bridge.now(some({ rooms: 1 }))
        compare(shown("nickname").text, "Leela ")
        press("save")
        compare(bridge.calls, [["set_nickname", "Leela"]])
        bridge.now(some({ nickname: "Leela" }))
        shown("node").text = "7510"
        press("save")
        compare(bridge.calls.slice(1), [["set_node", "7510"]])
        bridge.now(some({ nickname: "Leela", node: "127.0.0.1:7510" }))
        compare(shown("node").text, "127.0.0.1:7510")
        verify(!shown("save").enabled)
    }

    function test_a_request_is_answered_by_the_person() {
        start(some())
        bridge.intentRequested("r1", "chat.account.add", {}, "Hurdling Cats")
        verify(shown("adding").title.startsWith("Hurdling Cats asks"))
        bridge.now(some())
        compare(bridge.responses.length, 0)
        bridge.intentRequested("r2", "chat.account.add", {}, "")
        compare(bridge.responses, [["r1", false, null, "cancelled"]])
        press("allow")
        compare(bridge.responses[1], ["r2", true, { module: "hurdling_cats_freenet_module" }, ""])
        verify(!shown("adding"))
    }

    function test_files_that_cannot_be_opened() {
        start(shut({ type: "connecting" }))
        verify(!shown("shut"))
        verify(!shown("account"))
        bridge.now(shut({ type: "attention", value: "The system keyring is locked." }))
        compare(shown("shut").message, "The system keyring is locked.")
        verify(!shown("register"))
        press("retry")
        compare(bridge.calls, [["retry"]])
    }

    function test_warnings() {
        start(some())
        verify(!shown("keyInFile"))
        verify(!shown("outdated"))
        bridge.now(some({ key_in: "file", outdated: true }))
        verify(shown("keyInFile"))
        verify(shown("outdated"))
    }

    function test_refusals_and_silence_show() {
        start(some())
        bridge.refusal = "No <b>name</b>\u202e."
        shown("nickname").text = "x"
        press("save")
        compare(shown("error").message, "No <b>name</b> .")
        compare(shown("error").messageItem.textFormat, Text.PlainText)
        bridge.dead = true
        app.refresh()
        compare(shown("error").message, "The Freenet adapter is not answering.")
    }
}
