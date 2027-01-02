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
            property var answers: ({})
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
                          : { ok: method === "settings" ? settings : answers[method] || null }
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
        return Object.assign({ identities: [], known: false, preset: null, presets: ["logos.dev", "logos.test"],
                               networks: { private: null, joined: [], after_restart: false }, running: false,
                               connection: { type: "attention", value: "stopped" }, hide: false, hiding: { type: "off" },
                               busy: false, error: null, in_hub: false, ended: 0, backed_up: null, key_in: null }, more)
    }

    function identity(address, more) {
        return Object.assign({ address: address, name: null, primary: false, temporary: false, removed: false, error: null,
                               computers: [{ id: "3f2a91bc00", here: true }] }, more)
    }

    function me(name) { return identity("ab12", { name: name || null, primary: true }) }

    function some(more) {
        return none(Object.assign({ identities: [me()], preset: "logos.dev", running: true, connection: { type: "online" } }, more))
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

    function test_where_the_key_is() {
        start(none())
        verify(!shown("keyInFile") && !shown("keyInKeyring"), "not known yet")
        bridge.now(some({ key_in: "file" }))
        verify(shown("keyInFile"))
        verify(!shown("keyInKeyring"))
        bridge.now(some({ key_in: "keyring" }))
        verify(!shown("keyInFile"))
        verify(shown("keyInKeyring"))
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

    // As when chat_module hangs or died. "Start account" would look as if the account were gone.
    function test_an_account_that_does_not_answer_is_said_to_be_there() {
        const there = { known: true, preset: "logos.dev" }
        start(none(Object.assign({ connection: { type: "connecting" } }, there)))
        compare(shown("waiting").title, "Logos Chat is starting…")
        verify(!shown("start"))

        bridge.now(none(Object.assign({ connection: { type: "offline", value: "Logos Chat is not answering" }, error: "Logos Chat did not answer" }, there)))
        compare(shown("waiting").title, "Logos Chat isn't working now")
        verify(shown("waiting").message.startsWith("Logos Chat did not answer. Your account"))
        verify(!shown("error"))
        verify(shown("waiting").message.includes("still on this computer"))
        compare(shown("start").text, "Try again")
        press("start")
        compare(bridge.calls.pop(), ["start", "logos.dev"])

        bridge.now(some({ known: true }))
        verify(!shown("waiting"))
        verify(!shown("start"))
    }

    function test_an_address_shows_whole() {
        const address = "0123456789abcdef".repeat(4)
        width = 400
        start(some({ identities: [identity(address, { primary: true })] }))
        const item = shown("address")
        compare(item.text, address)
        verify(item.textItem.contentWidth <= item.width, item.textItem.contentWidth + " is wider than " + item.width)
        verify(item.textItem.lineCount > 1)
        width = 900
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
        start(some({ identities: [me("Fry")] }))
        compare(shown("ownName").text, "Fry")
        verify(!shown("setName").enabled)
        shown("ownName").text = "Leela "
        bridge.now(some({ identities: [me("Fry"), identity("cd34")], ended: 1 }))
        compare(shown("ownName").text, "Leela ")
        press("setName")
        compare(bridge.calls.pop(), ["set_name", "ab12", "Leela"])
    }

    function identities() {
        const all = []
        const look = item => {
            if (item.objectName === "identity" && item.visible)
                all.push(item)
            for (const child of item.children || [])
                look(child)
        }
        look(app)
        return all
    }

    function test_a_throwaway_identity_is_made() {
        start(some())
        compare(identities().length, 1)
        verify(!shown("remove"), "the first one stays")
        press("newIdentity")
        press("cancelIdentity")
        compare(bridge.calls.length, 0)
        press("newIdentity")
        shown("newName").text = " Leela "
        shown("throwaway").toggle()
        press("makeIdentity")
        compare(bridge.calls.pop(), ["new_identity", "Leela", true])
        bridge.now(some({ busy: true }))
        verify(!shown("makeIdentity").enabled)
        // It stays open if it fails, with what was typed.
        bridge.now(some({ error: "The directory can't be reached." }))
        compare(shown("newName").text, " Leela ")
        press("makeIdentity")
        bridge.now(some({ identities: [me(), identity("cd34", { name: "Leela", temporary: true })] }))
        verify(!shown("newName"))
        compare(identities().length, 2)
        verify(shown("identityNote", identities()[1]).text.startsWith("Throwaway"))
        press("newIdentity")
        press("makeIdentity")
        compare(bridge.calls.pop(), ["new_identity", "", false])
    }

    function test_removing_an_identity_is_asked_twice() {
        const other = address => identity(address, { name: "Leela" })
        start(some({ identities: [me(), other("cd34"), other("ef56")] }))
        press("remove")
        press("keepIdentity")
        press("remove")
        // Another one in its place isn't what was asked about.
        bridge.now(some({ identities: [me(), other("ef56")] }))
        verify(!shown("removeForGood"))
        press("remove")
        compare(bridge.calls.length, 0)
        press("removeForGood")
        compare(bridge.calls, [["remove_identity", "ef56"]])
    }

    function test_a_backup_is_saved_under_a_passphrase_typed_twice() {
        start(some({ identities: [me("Fry")] }))
        press("backUp")
        verify(!shown("saveBackup").enabled)
        shown("passphrase").text = "too short"
        shown("passphraseAgain").text = "too short"
        verify(!shown("saveBackup").enabled)
        shown("passphrase").text = "correct horse battery"
        verify(!shown("saveBackup").enabled)
        shown("passphraseAgain").text = "correct horse battery"
        verify(shown("saveBackup").enabled)
        shown("backup").save("file:///home/fry/My%20files/Fry.hcbackup")
        const file = "/home/fry/My files/Fry.hcbackup"
        compare(bridge.calls.pop(), ["save_backup", "ab12", file, "correct horse battery"])
        // It stays open if it fails, with what was typed.
        bridge.now(some({ identities: [me("Fry")], error: "The file exists already." }))
        verify(!shown("backupSaved"))
        compare(shown("passphrase").text, "correct horse battery")
        bridge.now(some({ identities: [me("Fry")], backed_up: file }))
        verify(shown("backupSaved").text.startsWith("Saved as " + file))
        verify(!shown("passphrase"))
        bridge.now(some({ identities: [me("Fry")] }))
        verify(shown("backupSaved"), "also when something else was asked for since")
        press("closeBackup")
        press("backUp")
        compare(shown("passphrase").text, "")
        verify(!shown("backupSaved"))
    }

    function test_a_backup_is_used() {
        start(some())
        press("useBackup")
        verify(!shown("newIdentity"))
        verify(!shown("restore").enabled)
        shown("restoring").file = "/home/fry/Fry.hcbackup"
        compare(shown("backupFile").text, "Fry.hcbackup")
        shown("backupPassphrase").text = "wrong"
        // The adapter is at it before it answers.
        bridge.settings = some({ busy: true })
        press("restore")
        compare(bridge.calls.pop(), ["restore_backup", "/home/fry/Fry.hcbackup", "wrong"])
        bridge.now(some({ error: "The passphrase is wrong." }))
        compare(shown("backupPassphrase").text, "wrong")
        shown("backupPassphrase").text = "correct horse battery"
        bridge.settings = some({ busy: true })
        press("restore")
        bridge.now(some({ identities: [identity("cd34", { primary: true })] }))
        verify(!shown("restoring"))
        compare(shown("address").text, "cd34")
    }

    function test_another_computer_is_removed_after_asking_twice() {
        const two = [{ id: "3f2a91bc00", here: false }, { id: "77aa000100", here: true }]
        start(some())
        verify(!shown("computers"), "with one there is nothing to say")
        bridge.now(some({ identities: [identity("ab12", { primary: true, computers: two })] }))
        compare(shown("computerName").text, "3F2A 91BC")
        press("removeComputer")
        press("keepComputer")
        press("removeComputer")
        compare(bridge.calls.length, 0)
        press("removeComputerForGood")
        compare(bridge.calls, [["remove_device", "ab12", "3f2a91bc00"]])
    }

    function test_a_computer_that_was_removed_says_so_and_comes_back() {
        start(some())
        verify(!shown("rejoin"))
        bridge.now(some({ identities: [identity("ab12", { primary: true, removed: true, computers: [{ id: "77aa", here: false }] })] }))
        press("rejoin")
        compare(bridge.calls.pop(), ["rejoin", "ab12"])
    }

    function test_an_identity_that_did_not_start_can_be_tried_again() {
        start(some())
        verify(!shown("start"))
        bridge.now(some({ identities: [me(), identity("cd34", { error: "Its files are damaged." })] }))
        compare(shown("identityNote", identities()[1]).text, "It didn't start: Its files are damaged.")
        press("start")
        compare(bridge.calls, [["start", "logos.dev"]])
    }

    function test_hiding_says_what_the_network_really_does_data() {
        return [
            { tag: "off", hide: false, hiding: { type: "off" }, says: "" },
            { tag: "on", hide: true, hiding: { type: "on" }, says: "On:" },
            { tag: "starting", hide: true, hiding: { type: "starting" }, says: "It starts" },
            { tag: "after a restart", hide: true, hiding: { type: "after_restart" }, says: "Not yet: it starts when you restart Basecamp." },
            { tag: "failed", hide: true, hiding: { type: "failed", value: "Another app\u202e was first." }, says: "Not working, so nothing is sent: Another app  was first. Restart" },
            { tag: "still on", hide: false, hiding: { type: "still_on" }, says: "Still on" }
        ]
    }

    function test_hiding_says_what_the_network_really_does(data) {
        start(some({ hide: data.hide, hiding: data.hiding }))
        compare(shown("hide").checked, data.hide)
        const says = shown("hiding")
        compare(!!says, data.says !== "")
        if (says)
            compare(says.text.slice(0, data.says.length), data.says)
        // Nothing goes out then, so it isn't called connected.
        const state = ["after_restart", "failed"].includes(data.hiding.type) ? "Sending nothing, see below" : "Connected"
        compare(shown("connection").text, state)
    }

    function test_hiding_is_switched_also_before_the_start() {
        start(none())
        shown("hide").toggle()
        shown("hide").toggled()
        compare(bridge.calls.pop(), ["hide", true])
        bridge.now(none({ hide: true, hiding: { type: "starting" } }))
        verify(shown("hide").checked)
        // A refusal puts the switch back.
        bridge.refusal = "That can't be saved."
        shown("hide").toggle()
        shown("hide").toggled()
        compare(bridge.calls.pop(), ["hide", false])
        verify(shown("hide").checked)
        compare(shown("error").message, "That can't be saved.")
    }

    readonly property var family: ({ id: "f00d", name: "Royer\u202e family" })

    function test_joining_a_private_network_says_first_who_runs_it() {
        start(none())
        bridge.answers = { read_invitation: { id: "f00d", name: "Royer\u202e family", hosts: ["chat.example.org"], private_lookups: false,
                                              known: false, text: "{}" } }
        press("joinNetwork")
        verify(!shown("readInvitation").enabled)
        shown("invitation").text = "{ pasted }"
        press("readInvitation")
        compare(bridge.calls, [["read_invitation", "{ pasted }"]])
        compare(shown("joiningTitle").text, "Join Royer  family?")
        compare(shown("hosts").text, "chat.example.org")
        verify(shown("joiningText").text.includes("your internet provider"))
        press("join")
        compare(bridge.calls.pop(), ["join", "{}"])
        verify(!shown("joining"))
    }

    function test_an_invitation_that_is_none_is_refused_in_place() {
        start(some())
        bridge.refusal = "that isn't an invitation"
        press("joinNetwork")
        shown("invitation").text = "hello"
        press("readInvitation")
        compare(shown("joiningError").message, "That isn't an invitation")
        verify(!shown("error"))
        verify(shown("invitation"))
        press("cancelJoining")
        verify(!shown("joiningError"))
    }

    function test_a_private_network_shows_and_can_be_left() {
        start(some({ networks: { private: family, joined: [family], after_restart: false } }))
        compare(shown("network").text, "Royer  family (private)")
        verify(shown("privateText"))
        verify(!shown("hide"), "it has no mix network")
        press("copyInvitation")
        compare(bridge.calls.pop(), ["invitation"])
        compare(shown("useNetwork").text, "Go to Logos' public network")
        press("useNetwork")
        compare(bridge.calls.pop(), ["use_network", ""])
        bridge.now(some({ networks: { private: null, joined: [family], after_restart: true } }))
        compare(shown("afterRestart").title, "Restart Basecamp to go to Logos' public network")
        compare(shown("useNetwork").text, "Go to Royer  family")
        verify(!shown("network"))
    }

    function test_nothing_says_that_we_are_on_a_private_network_before_the_restart() {
        start(some({ networks: { private: family, joined: [family], after_restart: true } }))
        verify(shown("afterRestart"))
        verify(!shown("privateText"))
    }

    function test_a_private_network_is_tried_again_without_choosing_one() {
        start(none({ networks: { private: family, joined: [family], after_restart: false } }))
        verify(shown("start"))
        verify(!shown("preset"))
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

    function test_a_request_for_an_account_is_answered_once_started() {
        start(none())
        bridge.intentRequested("r1", "chat.account.add", {}, "hurdling_cats_ui")
        compare(shown("adding").title, "Hurdling Cats asks for a Logos Chat account")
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
        bridge.refusal = "No <b>name</b>\u202e."
        shown("ownName").text = "x"
        press("setName")
        compare(shown("error").message, "No <b>name</b> .")
        compare(shown("error").messageItem.textFormat, Text.PlainText)
        bridge.dead = true
        app.refresh()
        compare(shown("error").message, "The Logos Chat adapter is not answering.")
    }
}
