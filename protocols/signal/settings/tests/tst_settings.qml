import QtQuick
import QtTest

import ".."

TestCase {
    id: test
    name: "SignalSettings"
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
                moduleEventReceived("hurdling_cats_signal_module", "settings_changed", null)
            }
        }
    }
    Component { id: apps; Main {} }

    function none(more) {
        return Object.assign({ account: null, link: null, busy: null, error: null, key_in: "keyring", in_hub: false }, more)
    }

    function some(account, more) {
        return none(Object.assign({ account: Object.assign({
            phone: "+41791234567", name: "Marmalade", state: { type: "online" }, open: true, device: "Hurdling Cats", read_receipts: true, waiting: false,
            history: { type: "here" }
        }, account) }, more))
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

    // As long as Signal's, with made-up keys. run.sh reads it back from the picture.
    readonly property string url: "sgnl://linkdevice?uuid=TestTestTestTestTestTe%3D%3D&pub_key=BTestTestTestTestTestTestTestTestTestTestTest&capabilities=backup4%2Cbackup5"

    function test_linking() {
        start(none())
        compare(shown("device").text, "Hurdling Cats")
        shown("device").text = " "
        verify(!shown("link").enabled)
        shown("device").text = "Cat flap "
        press("link")
        compare(bridge.calls.pop(), ["link_device", "Cat flap"])
        bridge.now(none({ busy: "linking" }))
        verify(!shown("qr"))
        bridge.now(none({ busy: "linking", link: url }))
        verify(shown("how").text.indexOf("Linked devices") > 0)
        verify(shown("how").text.indexOf("transfer your message history") > 0)
        const code = shown("qr")
        verify(code.valid && code.fits)
        const picture = grabImage(app)
        // Black on white, whatever the theme.
        const edge = code.mapToItem(app, code.width / 2, 5)
        verify(Qt.colorEqual(picture.pixel(edge.x, edge.y), "white"))
        picture.save(Qt.resolvedUrl("qr.out.png").toString().replace("file://", ""))
        // An expired code is replaced.
        bridge.now(none({ busy: "linking", link: url + "2" }))
        compare(shown("qr").text, url + "2")
        press("cancelLink")
        compare(bridge.calls.pop(), ["cancel_link"])
        bridge.now(none({ error: "Cancelled." }))
        compare(shown("error").message, "Cancelled.")
        verify(!shown("qr"))
    }

    function test_the_account() {
        start(some())
        compare(shown("phone").text, "+41791234567")
        compare(shown("name").text, "Marmalade")
        compare(shown("state").text, "Connected")
        compare(shown("device").text, "Hurdling Cats")
        verify(shown("receipts").text.startsWith("People"))
        verify(shown("licence").text.indexOf("AGPL-3.0") > 0)
        bridge.now(some({ read_receipts: false, state: { type: "attention", value: "Signal no longer knows this device." } }))
        verify(shown("receipts").text.startsWith("Nobody"))
        compare(shown("state").text, "Signal no longer knows this device.")
        verify(!shown("waiting"))
        bridge.now(some({ waiting: true }))
        verify(shown("waiting"))
    }

    function test_what_became_of_older_messages() {
        start(some({ history: { type: "coming" } }))
        verify(shown("history").text.indexOf("Keep Signal open") > 0)
        bridge.now(some())
        verify(shown("history").text.indexOf("were taken from your phone") > 0)
        bridge.now(some({ history: { type: "missing", value: "They didn't arrive\u202e in time." } }))
        verify(shown("history").text.indexOf("They didn't arrive  in time. To try for them, unlink") > 0)
        bridge.now(some({ history: { type: "not_asked" } }))
        verify(shown("history").text.indexOf("was linked before") > 0)
        verify(shown("history").text.indexOf("unlink this device below and link it again") > 0)
        bridge.now(some({ history: null }))
        verify(!shown("history"))
    }

    function test_a_key_in_a_file_is_said() {
        start(some({}, { key_in: "file" }))
        verify(shown("keyInFile"))
        verify(!shown("keyInKeyring"))
        bridge.now(some())
        verify(!shown("keyInFile"))
        verify(shown("keyInKeyring"))
    }

    function test_unlinking_asks_first() {
        start(some())
        press("unlink")
        compare(bridge.calls.length, 0)
        press("confirmUnlink")
        compare(bridge.calls.pop(), ["unlink", false])
        press("forceUnlink")
        compare(bridge.calls.pop(), ["unlink", true])
    }

    function test_an_account_that_cannot_open() {
        start(some({ open: false, state: { type: "attention", value: "The system keyring is locked." } }))
        verify(shown("why").text.indexOf("keyring is locked") > 0)
        press("remove")
        compare(bridge.calls.length, 0)
        press("remove")
        compare(bridge.calls.pop(), ["unlink", true])
        press("retry")
        compare(bridge.calls.pop(), ["retry"])
    }

    function test_connecting() {
        start(some())
        press("register")
        compare(bridge.requests[0].intent, "chat.adapter.register")
        compare(bridge.requests[0].params, { module: "hurdling_cats_signal_module" })
        bridge.requests[0].done({ ok: false, error: "cancelled" })
        compare(shown("connected").text, "Not connected: you cancelled.")
        bridge.now(some({}, { in_hub: true }))
        verify(!shown("register"))
        compare(shown("connected").text, "Connected")
    }

    function test_a_request_for_an_account_is_answered_once_linked() {
        start(none())
        bridge.intentRequested("r1", "chat.account.add", {}, "Hurdling Cats")
        verify(shown("adding"))
        compare(bridge.responses.length, 0)
        bridge.now(some())
        compare(bridge.responses, [["r1", true, { module: "hurdling_cats_signal_module" }, ""]])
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
        compare(bridge.responses[1], ["r2", true, { module: "hurdling_cats_signal_module" }, ""])
    }

    function test_refusals_and_silence_show() {
        start(none())
        bridge.refusal = "Enter a <b>good</b> name\u202e."
        press("link")
        compare(shown("error").message, "Enter a <b>good</b> name .")
        compare(shown("error").messageItem.textFormat, Text.PlainText)
        bridge.dead = true
        app.refresh()
        compare(shown("error").message, "The Signal adapter is not answering.")
    }

    function test_every_screen_fits_a_phone() {
        start(none())
        app.width = 360
        for (const s of [none(), none({ busy: "linking", link: url }), some({ device: "x".repeat(50) }, { key_in: "file" }),
                         some({ history: { type: "missing", value: "They are too large to be read here." } }),
                         some({ open: false, state: { type: "attention", value: "The system keyring is locked." } })]) {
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
