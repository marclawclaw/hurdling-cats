import QtQuick
import QtTest

import "../qml/HurdlingCats"
import "../qml/HurdlingCats/logic.js" as Logic

TestCase {
    name: "Alerts"

    property var bridge
    property var store

    Component { id: bridges; FakeBridge {} }
    Component { id: stores; Store { retryDelay: 20; listPause: 0; forgetAfter: 50 } }

    function init() {
        bridge = createTemporaryObject(bridges, this)
        bridge.adapterList = [bridge.adapter("one")]
        bridge.chatList = [bridge.chat("one", "x"), bridge.chat("one", "y", 2)]
        store = createTemporaryObject(stores, this, { bridge: bridge })
    }

    function change(id, how) {
        bridge.edit({ conversation: id }, how)
        bridge.event("conversations_changed")
    }
    function arrives(id, text) { change(id, c => { ++c.unread; ++c.mentions; c.preview = text || "a secret" }) }
    function read(id) { change(id, c => { c.unread = c.mentions = 0 }) }

    // What the desktop was asked since this was last called: "title: text", or "-" and the chat for one taken away.
    property int _from: 0
    function asked() {
        const all = bridge.calls.filter(c => c.method === "notify" || c.method === "withdraw")
        const fresh = all.slice(_from).map(c => c.method === "notify" ? c.args[1] + ": " + c.args[2] : "-" + JSON.parse(c.args[0]).conversation)
        _from = all.length
        return fresh
    }
    function cleanup() { _from = 0 }

    function test_a_message_is_told_without_its_text() {
        compare(asked(), [], "told of what was there before")
        arrives("x")
        compare(asked(), ["Chat x: New message"])
        arrives("x")
        compare(asked(), ["Chat x: 2 new messages"])
        bridge.event("conversations_changed")
        compare(asked(), [], "told twice")
        read("x")
        compare(asked(), ["-x"])
    }

    function test_nothing_while_the_person_looks() {
        store.seen(Date.now())
        arrives("x")
        compare(asked(), [])
        store.unseen()
        bridge.event("conversations_changed")
        compare(asked(), [], "told of what they saw in the list")
        arrives("x")
        compare(asked(), ["Chat x: 2 new messages"])
    }

    function test_the_person_chooses_what_is_told_data() {
        return [{ tag: "off", told: [] }, { tag: "bare", told: ["Hurdling Cats: New message"] },
                { tag: "name", told: ["Chat x: New message"] }, { tag: "text", told: ["Chat x: a secret"] }]
    }
    function test_the_person_chooses_what_is_told(data) {
        store.setUi({ alerts: data.tag })
        arrives("x")
        compare(asked(), data.told)
    }

    function test_the_desktop_gets_no_text_that_disappears() {
        store.setUi({ alerts: "text" })
        change("x", c => c.disappearing = { after_s: 30, can_set: true })
        arrives("x")
        compare(asked(), ["Chat x: New message"])
    }

    function test_turning_it_off_takes_them_away() {
        arrives("x")
        asked()
        store.setUi({ alerts: "off" })
        compare(asked(), ["-x"])
        compare(bridge.calls.filter(c => c.method === "set_count").pop().args, [0])
    }

    function test_nothing_before_the_choice_is_known() {
        const slow = createTemporaryObject(bridges, this, { adapterList: bridge.adapterList, chatList: bridge.chatList, failures: { ui_state: "unavailable" } })
        bridge = slow
        store = createTemporaryObject(stores, this, { bridge: slow })
        arrives("x")
        compare(asked(), [])
        compare(slow.called("set_count").length, 0)
    }

    function test_a_throwaway_identity_is_never_named() {
        store.setUi({ alerts: "text" })
        bridge.adapterList = [Object.assign(bridge.adapter("one"), { accounts: [Object.assign(bridge.adapter("one").accounts[0], { temporary: true })] })]
        bridge.event("adapters_changed")
        arrives("x")
        compare(asked(), ["Hurdling Cats: New message"])
    }

    function test_a_muted_chat_is_silent() {
        bridge.chatList = bridge.chatList.map(l => Object.assign({}, l, { mark: { pinned: false, muted: true, name: null } }))
        arrives("x")
        compare(asked(), [])
        compare(store.alerts.count, 0)
    }

    function test_a_channel_only_tells_of_mentions() {
        change("x", c => { c.kind = "channel" })
        change("x", c => { c.unread = 5 })
        compare(asked(), [])
        change("x", c => { c.mentions = 1 })
        compare(asked(), ["Chat x: 1 mention"])
        bridge.spaceList = [bridge.space("one", "s", { "": ["x"] })]
        bridge.spaceList[0].mark.muted = true
        change("x", c => { c.mentions = 2 })
        compare(asked(), ["-x"], "its space is muted")
    }

    function test_a_new_chat_is_told_and_so_is_an_invitation() {
        const invited = bridge.chat("one", "z")
        invited.conversation.state = { type: "invited" }
        bridge.chatList = bridge.chatList.concat([bridge.chat("one", "w", 1), invited])
        bridge.event("conversations_changed")
        compare(asked().sort(), ["Chat w: New message", "Chat z: Invitation"])
    }

    function test_an_account_that_comes_is_not_news_and_what_came_while_it_was_away_is() {
        bridge.adapterList = bridge.adapterList.concat([bridge.adapter("two")])
        bridge.chatList = bridge.chatList.concat([bridge.chat("two", "b", 9)])
        bridge.event("adapters_changed")
        compare(asked(), [])
        const all = bridge.chatList
        bridge.chatList = all.slice(0, 2)
        bridge.event("conversations_changed")
        bridge.chatList = all
        bridge.event("conversations_changed")
        compare(asked(), [], "its old messages are told again")
        arrives("b")
        compare(asked(), ["Chat b: 10 new messages"])
    }

    function test_an_account_that_is_removed_takes_its_notifications_along() {
        arrives("x")
        asked()
        bridge.adapterList = [Object.assign(bridge.adapter("one"), { accounts: [] })]
        bridge.chatList = []
        bridge.event("adapters_changed")
        compare(asked(), ["-x"])
    }

    function test_the_last_word_counts_when_the_desktop_is_slow() {
        arrives("x")
        asked()
        bridge.hold = true
        const wants = (k, text) => store.alerts._ask(k, "notify", [JSON.stringify({ conversation: k }), k, text])
        wants("a", "1")
        wants("a", "2")
        wants("b", "1")
        wants("a", "3")
        compare(asked(), ["a: 1"], "more than one at a time")
        bridge.hold = false
        bridge.release()
        compare(asked(), ["a: 3", "b: 1"])
    }

    function test_an_account_that_is_still_opening_has_no_news() {
        const opening = bridge.adapter("two")
        opening.accounts[0].state = { type: "connecting" }
        bridge.adapterList = bridge.adapterList.concat([opening])
        bridge.event("adapters_changed")
        bridge.chatList = bridge.chatList.concat([bridge.chat("two", "b", 9)])
        bridge.event("conversations_changed")
        compare(asked(), [])
    }

    function test_an_account_that_is_not_listed_may_be_a_throwaway() {
        store.setUi({ alerts: "text" })
        bridge.adapterList = []
        bridge.event("adapters_changed")
        arrives("x")
        compare(asked(), ["Hurdling Cats: New message"])
    }

    function test_a_chat_that_is_left_takes_its_notification_along() {
        arrives("x")
        asked()
        bridge.chatList = bridge.chatList.slice(1)
        bridge.event("conversations_changed")
        compare(asked(), ["-x"])
    }

    function test_choosing_less_takes_away_what_shows_more() {
        store.setUi({ alerts: "text" })
        arrives("x")
        asked()
        store.setUi({ alerts: "name" })
        compare(asked(), ["-x"])
    }

    function test_what_an_earlier_start_left_is_taken_away() {
        const first = bridge.calls.findIndex(c => c.method === "clear_notifications")
        verify(first >= 0 && first < bridge.calls.findIndex(c => c.method === "set_count"))
        store.destroy()
        tryVerify(() => bridge.called("clear_notifications").length === 2)
    }

    function test_the_count_is_of_chats() {
        compare(store.alerts.count, 1)
        arrives("x")
        compare(store.alerts.count, 2)
        read("y")
        compare(bridge.called("set_count").map(c => c.args[0]), [1, 2, 1])
    }

    function test_a_click_opens_the_chat() {
        let called = 0
        store.called.connect(() => ++called)
        bridge.event("notification_clicked", bridge.chatList[1].place)
        compare(store.selected.conversation, "y")
        compare(called, 1)
        compare(bridge.requests.map(r => [r.intent, r.params.app]), [["basecamp.apps.launch", "hurdling_cats_ui"]])
        bridge.event("notification_clicked", bridge.chat("one", "gone").place)
        compare(store.selected.conversation, "y")
    }

    function test_a_desktop_that_shows_none_says_why() {
        bridge.failures = { notify: "not_possible" }
        arrives("x")
        compare(store.alerts.why, "no")
        bridge.failures = {}
        arrives("x")
        compare(store.alerts.why, "")
    }
}
