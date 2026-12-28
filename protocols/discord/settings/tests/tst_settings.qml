import QtQuick
import QtTest

import ".."

TestCase {
    id: test
    name: "DiscordSettings"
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
                moduleEventReceived("hurdling_cats_discord_module", "settings_changed", null)
            }
        }
    }
    Component { id: apps; Main {} }

    function none(more) {
        return Object.assign({ account: null, busy: false, error: null, token_in: "keyring", in_hub: false }, more)
    }

    function bot(state, more) {
        const account = { person: false, address: "hurdler#0042", name: null, state: state, servers: ["Cat club"], limited: null,
                          invite: "https://discord.com/oauth2/authorize?client_id=6&scope=bot&permissions=309237713984" }
        return none({ account: Object.assign(account, more) })
    }

    function some(more) {
        return Object.assign(bot({ type: "online" }), more)
    }

    function person(more) {
        const account = { person: true, address: "zoe", name: "Zoe", invite: null, state: { type: "online" }, servers: ["Cat club"], limited: null }
        return none({ account: Object.assign(account, more) })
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

    function test_signing_in() {
        start(none())
        verify(!shown("token"))
        press("chooseBot")
        verify(!shown("understood"))
        verify(shown("asBot").message.indexOf("doesn't see your own servers") > 0)
        verify(shown("steps").text.indexOf("Message Content Intent") > 0)
        verify(!shown("address"))
        verify(!shown("register"))
        verify(!shown("signIn").enabled)
        const token = shown("token")
        compare(token.echoMode, TextInput.Password)
        token.text = " a.b.c "
        press("signIn")
        compare(bridge.calls.pop(), ["sign_in", "a.b.c"])
        compare(token.text, "")
        bridge.now(none({ error: "Discord doesn't accept this token." }))
        compare(shown("error").message, "Discord doesn't accept this token.")
        bridge.now(some())
        compare(shown("address").text, "hurdler#0042")
        compare(shown("state").text, "Connected")
        compare(shown("servers").text, "Cat club")
        verify(shown("invite").text.indexOf("permissions=309237713984") > 0)
        verify(!shown("token"))
        verify(!shown("steps"))
        verify(!shown("retry"))
    }

    function test_signing_in_as_yourself_takes_a_yes_to_the_risk() {
        start(none())
        verify(!shown("asPerson"))
        press("choosePerson")
        verify(shown("asPerson").message.indexOf("rules forbid") > 0)
        verify(shown("personSteps").text.indexOf("without logging out") > 0)
        verify(!shown("steps"))
        const token = shown("token")
        compare(token.echoMode, TextInput.Password)
        token.text = " a.b.c "
        verify(!shown("signIn").enabled)
        shown("understood").checked = true
        press("signIn")
        compare(bridge.calls, [["sign_in_as_person", "a.b.c"]])
        compare(token.text, "")
        bridge.now(person())
        compare(shown("address").text, "zoe")
        verify(shown("asPerson"))
        verify(!shown("invite"))
        verify(!shown("asBot"))
        verify(shown("limits").text.indexOf("only with friends") > 0)
        press("disconnect")
        verify(shown("disconnectSection").message.indexOf("change your password") > 0)
    }

    function test_a_persons_token_is_replaced_by_a_persons() {
        start(person({ state: { type: "attention", value: "Discord no longer accepts this token." } }))
        press("replace")
        verify(shown("personSteps"))
        shown("token").text = "d.e.f"
        press("signIn")
        compare(bridge.calls.pop(), ["sign_in_as_person", "d.e.f"])
    }

    function test_what_is_wrong_and_its_fix_show() {
        start(bot({ type: "attention", value: "Turn on \"Message Content Intent\"\u202e." }))
        compare(shown("state").text, "Turn on \"Message Content Intent\" .")
        press("retry")
        compare(bridge.calls.pop(), ["retry"])
        verify(!shown("token"))
        press("replace")
        shown("token").text = "d.e.f"
        press("signIn")
        compare(bridge.calls.pop(), ["sign_in", "d.e.f"])
        bridge.now(bot({ type: "online" }, { limited: "40 s", servers: [] }))
        verify(shown("limited").text.indexOf("40 s") > 0)
        verify(shown("servers").text.indexOf("None yet") === 0)
    }

    function test_connecting() {
        start(some())
        press("register")
        compare(bridge.requests[0].intent, "chat.adapter.register")
        compare(bridge.requests[0].params, { module: "hurdling_cats_discord_module" })
        bridge.requests[0].done({ ok: false, error: "cancelled" })
        compare(shown("connected").text, "Not connected: you cancelled.")
        bridge.now(some({ in_hub: true }))
        compare(shown("connected").text, "Connected")
        verify(!shown("register"))
    }

    function test_disconnecting_is_asked_first() {
        start(some())
        press("disconnect")
        compare(bridge.calls, [])
        press("stay")
        verify(!shown("disconnectSection"))
        press("disconnect")
        press("confirmDisconnect")
        compare(bridge.calls.pop(), ["disconnect"])
        bridge.now(none())
        verify(!shown("disconnect"))
        verify(shown("chooseBot"))
    }

    function test_where_the_token_is_shows() {
        start(none({ token_in: "file" }))
        verify(shown("tokenInFile"))
        verify(!shown("tokenInKeyring"))
        bridge.now(some())
        verify(!shown("tokenInFile"))
        compare(shown("tokenInKeyring").text, "The token is in the system keyring.")
    }

    function test_a_request_for_an_account_is_answered_once_signed_in() {
        start(none())
        bridge.intentRequested("r1", "chat.account.add", {}, "Hurdling Cats")
        verify(shown("adding"))
        bridge.now(bot({ type: "connecting" }))
        compare(bridge.responses.length, 0)
        bridge.now(some())
        compare(bridge.responses, [["r1", true, { module: "hurdling_cats_discord_module" }, ""]])
        bridge.now(some())
        compare(bridge.responses.length, 1)
    }

    function test_a_request_when_there_is_a_bot_waits_for_the_person() {
        start(some())
        bridge.intentRequested("r1", "chat.account.add", {}, "")
        bridge.now(some())
        compare(bridge.responses.length, 0)
        bridge.intentRequested("r2", "chat.account.add", {}, "")
        compare(bridge.responses, [["r1", false, null, "cancelled"]])
        press("useAccount")
        compare(bridge.responses[1], ["r2", true, { module: "hurdling_cats_discord_module" }, ""])
    }

    function test_refusals_and_silence_show() {
        start(some())
        bridge.refusal = "No <b>bot</b>\u202e."
        app.act("retry", [])
        compare(shown("error").message, "No <b>bot</b> .")
        compare(shown("error").messageItem.textFormat, Text.PlainText)
        bridge.dead = true
        app.refresh()
        compare(shown("error").message, "The Discord adapter is not answering.")
    }
}
