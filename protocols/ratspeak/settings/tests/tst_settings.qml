import QtQuick
import QtTest

import ".."

TestCase {
    id: test
    name: "RatspeakSettings"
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
                moduleEventReceived("hurdling_cats_ratspeak_module", "settings_changed", null)
            }
        }
    }
    Component { id: apps; Main {} }

    function some(more) {
        return Object.assign({ state: { type: "online" }, open: true, name: "Alice", address: "9aa01f933354139349e4590a3d598331",
                               connections: [{ name: "mesh.example.org:4242", state: "up" }], local: false, in_hub: false,
                               servers: [{ id: "ruby", name: "Ruby", runs_it: "ratspeak", place: "", limits: "" },
                                         { id: "diamond", name: "Diamond", runs_it: "ratspeak", place: "", limits: "Not more than 50." },
                                         { id: "rmap", name: "RMAP", runs_it: "community", place: "Italy", limits: "" }],
                               discovery: "off", found: [] }, more)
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

    function test_from_a_name_to_a_connection() {
        start(some({ state: { type: "attention", value: "Choose your name in Ratspeak Settings." }, open: false, name: "", address: "", connections: [] }))
        compare(shown("state").text, "Choose your name to start")
        verify(!shown("address"))
        verify(!shown("server"))
        verify(!shown("save").enabled)
        shown("nickname").text = " Alice "
        press("save")
        compare(bridge.calls, [["set_name", "Alice"]])

        bridge.now(some({ state: { type: "attention", value: "Nobody can be reached yet." }, connections: [] }))
        compare(shown("state").text, "Connect to a server below")
        compare(shown("address").text, "9aa01f933354139349e4590a3d598331")
        verify(!shown("addConnection").enabled)
        shown("server").text = "mesh.example.org"
        bridge.refusal = "Give a server as host:port."
        press("addConnection")
        compare(shown("error").message, "Give a server as host:port.")
        compare(shown("server").text, "mesh.example.org")
        bridge.refusal = null
        shown("server").text = "mesh.example.org:4242"
        press("addConnection")
        compare(bridge.calls[2], ["add_connection", "mesh.example.org:4242"])
        compare(shown("server").text, "")
        verify(!shown("error"))

        bridge.now(some({ state: { type: "connecting" }, connections: [{ name: "mesh.example.org:4242", state: "connecting" }] }))
        compare(shown("connection0").text, "mesh.example.org:4242")
        compare(shown("connectionState0").text, "Connecting…")
        bridge.now(some())
        compare(shown("connectionState0").text, "Connected")
        compare(shown("state").text, "Connected")
    }

    function test_a_server_is_chosen() {
        start(some({ state: { type: "attention", value: "Nobody can be reached yet." }, connections: [] }))
        verify(shown("sees").text.includes("your IP address"))
        verify(shown("alone"))
        compare(bridge.calls, [])
        compare([shown("ratspeaks0").text, shown("communitys0").text, shown("communitysAbout0").text], ["Ruby", "RMAP", "Italy"])
        compare(shown("ratspeaksConnect0").Accessible.name, "Connect to Ruby")
        press("ratspeaksConnect0")
        press("communitysConnect0")
        compare(bridge.calls, [["join_server", "ruby", false], ["join_server", "rmap", false]])
        bridge.now(some({ state: { type: "connecting" }, connections: [{ name: "Ruby", state: "connecting" }] }))
        verify(!shown("ratspeaks0") && !shown("alone"))
        press("moreServers")
        press("ratspeaksConnect1")
        verify(shown("limited"))
        press("moreServers")
        verify(!shown("ratspeaks0"))
        press("moreServers")
        verify(shown("ratspeaks0") && !shown("limited"))
    }

    function test_a_connection_says_where_it_leads() {
        start(some({ connections: [{ name: "Ruby", state: "up", address: "false.example.org:1" }, { name: "Emerald", state: "up" }] }))
        compare(shown("connectionState0").text, "Connected, false.example.org:1")
        compare(shown("connectionState1").text, "Connected")
    }

    function test_a_refusal_comes_into_view() {
        height = 500
        start(some())
        const view = app.children.find(c => c.contentItem && c.contentItem.contentY !== undefined).contentItem
        view.contentY = 300
        bridge.refusal = "No."
        press("moreServers")
        shown("server").text = "x"
        press("addConnection")
        compare(view.contentY, 0)
        height = 1200
    }

    function test_limits_are_shown_before_connecting() {
        start(some({ state: { type: "attention", value: "" }, connections: [] }))
        compare(shown("ratspeaksAbout1").text, "Has stricter limits")
        press("ratspeaksConnect1")
        compare(bridge.calls, [])
        compare([shown("limited").title, shown("limited").message], ["Diamond has limits", "Not more than 50."])
        press("refuseLimits")
        verify(!shown("limited"))
        press("ratspeaksConnect1")
        press("acceptLimits")
        compare(bridge.calls, [["join_server", "diamond", true]])
        verify(!shown("limited"))
    }

    function test_servers_are_found_when_asked() {
        start(some({ connections: [], state: { type: "attention", value: "" } }))
        verify(!shown("find"))
        bridge.now(some())
        verify(!shown("find").checked && !shown("join") && !shown("foundNone"))
        mouseClick(shown("find"))
        compare(bridge.calls, [["discover", "list"]])
        verify(!shown("find").checked)
        bridge.now(some({ discovery: "list" }))
        verify(shown("find").checked && !shown("join").checked && shown("foundNone"))
        verify(shown("foundNone").text.startsWith("No other servers found so far"))
        bridge.now(some({ discovery: "list", found: [{ id: "c", name: "<b>Cat</b>\u202e cafe", address: "cafe.example.org:4242", joined: false },
                                                     { id: "d", name: "Dog", address: "dog.example.org:1", joined: true }] }))
        verify(!shown("foundNone"))
        compare([shown("found0").text, shown("found0").textFormat], ["<b>Cat</b>  cafe", Text.PlainText])
        compare(shown("foundAbout1").text, "dog.example.org:1, connected")
        verify(!shown("foundConnect1"))
        press("foundConnect0")
        mouseClick(shown("join"))
        compare(bridge.calls.slice(1), [["join_found", "c"], ["discover", "join"]])
        bridge.now(some({ discovery: "join" }))
        mouseClick(shown("join"))
        mouseClick(shown("find"))
        compare(bridge.calls.slice(3), [["discover", "list"], ["discover", "off"]])
    }

    function test_connections_that_fail_can_be_removed() {
        start(some({ state: { type: "offline", value: "None of the servers\u202e can be reached." },
                     connections: [{ name: "a.example.org:1", state: "failing" }, { name: "b.example.org:2", state: "failing" }] }))
        verify(shown("trouble").message.startsWith("None of the servers  can be reached."))
        compare(shown("state").text, "No connection")
        compare(shown("connectionState1").text, "Can't be reached")
        press("removeConnection1")
        compare(bridge.calls, [["remove_connection", "b.example.org:2"]])
        bridge.now(some())
        verify(!shown("trouble"))
        verify(!shown("removeConnection1"))
    }

    function test_the_local_network_shows_what_the_adapter_says() {
        start(some())
        bridge.refusal = "This computer has no network."
        mouseClick(shown("local"))
        compare(bridge.calls, [["use_local_network", true]])
        compare(shown("error").message, "This computer has no network.")
        verify(!shown("local").checked)
        bridge.now(some({ local: true }))
        verify(shown("local").checked)
    }

    function test_connecting() {
        start(some())
        press("register")
        compare(bridge.requests[0].intent, "chat.adapter.register")
        compare(bridge.requests[0].params, { module: "hurdling_cats_ratspeak_module" })
        bridge.requests[0].done({ ok: false, error: "cancelled" })
        compare(shown("connected").text, "Not connected: you cancelled.")
        bridge.now(some({ in_hub: true }))
        verify(!shown("register"))
        verify(shown("connected").text.startsWith("Hurdling Cats shows your Ratspeak chats."))
    }

    function test_typing_is_kept() {
        start(some())
        shown("nickname").text = "Al"
        press("moreServers")
        shown("server").text = "mesh"
        bridge.now(some({ local: true }))
        compare(shown("nickname").text, "Al")
        compare(shown("server").text, "mesh")
        bridge.now(some({ name: "Al" }))
        verify(!shown("save").enabled)
    }

    function test_a_request_is_answered_by_the_person() {
        start(some())
        bridge.intentRequested("r1", "chat.account.add", {}, "Hurdling Cats")
        verify(shown("adding").title.startsWith("Hurdling Cats asks"))
        verify(!shown("adding").message.includes("Nobody can be reached"))
        bridge.now(some({ state: { type: "attention", value: "" }, connections: [] }))
        verify(shown("adding").message.includes("Nobody can be reached"))
        bridge.now(some())
        compare(bridge.responses.length, 0)
        bridge.intentRequested("r2", "chat.account.add", {}, "")
        compare(bridge.responses, [["r1", false, null, "cancelled"]])
        press("allow")
        compare(bridge.responses[1], ["r2", true, { module: "hurdling_cats_ratspeak_module" }, ""])
        verify(!shown("adding"))
        bridge.intentRequested("r3", "chat.account.add", {}, "")
        press("register")
        compare(bridge.responses[2], ["r3", true, { module: "hurdling_cats_ratspeak_module" }, ""])
        compare(bridge.requests.length, 0)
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
        compare(shown("error").message, "The Ratspeak adapter is not answering.")
    }
}
