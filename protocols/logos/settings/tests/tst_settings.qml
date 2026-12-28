import QtQuick
import QtTest

import ".."

TestCase {
    id: test
    name: "LogosSettings"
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
                moduleEventReceived("hurdling_cats_logos_module", "settings_changed", null)
            }
        }
    }
    Component { id: apps; Main {} }

    function none(more) {
        return Object.assign({ address: null, preset: null, presets: ["logos.dev", "logos.test"], running: false,
                               connection: { type: "attention", value: "stopped" }, busy: false, error: null, groups: [],
                               name: null, in_hub: false, ended: 0 }, more)
    }

    function some(more) {
        return none(Object.assign({ address: "ab12", preset: "logos.dev", running: true, connection: { type: "online" } }, more))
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

    function test_starting_the_account() {
        start(none())
        verify(!shown("address"))
        verify(!shown("register"))
        compare(shown("preset").currentText, "logos.dev")
        shown("preset").currentIndex = 1
        shown("preset").activated(1)
        bridge.now(none())
        press("start")
        compare(bridge.calls.pop(), ["start", "logos.test"])
        bridge.now(some())
        compare(shown("address").text, "ab12")
        verify(!shown("start"))
    }

    function test_connecting() {
        start(some())
        press("register")
        compare(bridge.requests[0].intent, "chat.adapter.register")
        compare(bridge.requests[0].params, { module: "hurdling_cats_logos_module" })
        bridge.requests[0].done({ ok: false, error: "cancelled" })
        compare(shown("connected").text, "Not connected: you cancelled.")
        bridge.now(some({ in_hub: true }))
        verify(!shown("register"))
        compare(shown("connected").text, "Hurdling Cats shows your Logos chats.")
    }

    function test_own_name_is_not_overwritten_while_typing() {
        start(some({ name: "Fry" }))
        compare(shown("ownName").text, "Fry")
        verify(!shown("setName").enabled)
        shown("ownName").text = "Leela "
        bridge.now(some({ name: "Fry", ended: 1 }))
        compare(shown("ownName").text, "Leela ")
        press("setName")
        compare(bridge.calls.pop(), ["set_name", "Leela"])
    }

    function test_deleting_ended_chats_is_asked_twice() {
        start(some())
        verify(!shown("deleteEnded"))
        bridge.now(some({ ended: 3 }))
        press("deleteEnded")
        press("keepEnded")
        compare(bridge.calls.length, 0)
        press("deleteEnded")
        press("deleteEnded")
        compare(bridge.calls, [["delete_ended"]])
    }

    function test_groups_keep_the_choice_when_news_arrives() {
        start(some())
        verify(!shown("invite"))
        shown("groupName").text = " Cats "
        press("createGroup")
        compare(bridge.calls.pop(), ["create_group", "Cats"])
        const a = { id: "a", name: "Ants", members: 1, joining: 0 }
        const b = { id: "b", name: "Bees\u202e<b>", members: 2, joining: 1 }
        bridge.now(some({ groups: [a, b] }))
        const combo = shown("group")
        combo.currentIndex = 1
        combo.activated(1)
        compare(combo.currentText, "Bees <b> (2, 1 joining)")
        bridge.now(some({ groups: [{ id: "0", name: "Aardvarks", members: 1, joining: 0 }, a, b] }))
        compare(combo.currentIndex, 2)
        shown("invitee").text = "cd34"
        press("invite")
        compare(bridge.calls.pop(), ["invite", "b", "cd34"])
    }

    function test_a_request_for_an_account_is_answered_once_started() {
        start(none())
        bridge.intentRequested("r1", "chat.account.add", {}, "Hurdling Cats")
        verify(shown("adding"))
        compare(bridge.responses.length, 0)
        bridge.now(some())
        compare(bridge.responses, [["r1", true, { module: "hurdling_cats_logos_module" }, ""]])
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
        compare(bridge.responses[1], ["r2", true, { module: "hurdling_cats_logos_module" }, ""])
    }

    function test_refusals_and_silence_show() {
        start(some())
        bridge.refusal = "No <b>group</b>\u202e."
        shown("groupName").text = "x"
        press("createGroup")
        compare(shown("error").message, "No <b>group</b> .")
        compare(shown("error").messageItem.textFormat, Text.PlainText)
        bridge.dead = true
        app.refresh()
        compare(shown("error").message, "The Logos Chat adapter is not answering.")
    }
}
