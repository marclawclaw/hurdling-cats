import QtQuick
import QtTest

import "../qml/HurdlingCats"

TestCase {
    name: "Store"

    property var bridge
    property var store

    Component { id: bridges; FakeBridge {} }
    Component { id: stores; Store { retryDelay: 20; launchWait: 100; showWait: 100 } }

    function init() {
        bridge = createTemporaryObject(bridges, this)
        bridge.adapterList = [bridge.adapter("one"), bridge.adapter("two")]
        bridge.chatList = [bridge.chat("one", "x"), bridge.chat("two", "y")]
        store = createTemporaryObject(stores, this, { bridge: bridge })
    }

    function place(i) { return bridge.chatList[i].place }
    function key(i) { return store.messages.get(i).key }
    function sends() { return bridge.called("act").map(c => JSON.parse(c.args[1])).filter(a => a.type === "send") }

    function test_window_is_newest_first_and_grows_backwards() {
        bridge.fill("x", 120)
        store.open(place(0))
        compare(store.messages.count, 50)
        compare(key(0), "x119")
        compare(store.older, "more")
        store.loadOlder()
        store.loadOlder()
        compare(store.messages.count, 120)
        compare(key(119), "x0")
        compare(store.older, "start")
        const asked = bridge.called("window").length
        store.loadOlder()
        compare(bridge.called("window").length, asked)
    }

    function test_history_that_is_gone_is_said() {
        bridge.fill("x", 2)
        bridge.olderAtStart = { x: "gone" }
        store.open(place(0))
        compare(store.older, "gone")
    }

    function test_change_reads_everything_loaded_again() {
        bridge.fill("x", 500)
        store.open(place(0))
        for (let i = 0; i < 6; ++i)
            store.loadOlder()
        compare(store.messages.count, 350)
        bridge.history.x[160].body = { type: "deleted" }
        bridge.history.x.push(bridge.message("new", "hello", false))
        bridge.event("changed", place(0))
        compare(key(0), "new")
        verify(store.messages.count >= 351)
        const edited = []
        for (let i = 0; i < store.messages.count; ++i)
            if (key(i) === "x160")
                edited.push(JSON.parse(store.messages.get(i).json).body.type)
        compare(edited, ["deleted"])
        verify(bridge.called("window").every(c => c.args[2] <= 200))
    }

    function test_a_late_window_does_not_land_in_another_chat() {
        bridge.fill("x", 3)
        bridge.fill("y", 1)
        bridge.hold = true
        store.open(place(0))
        store.open(place(1))
        bridge.release()
        compare(store.messages.count, 1)
        compare(key(0), "y0")
    }

    function test_many_events_make_one_read_at_a_time() {
        bridge.fill("x", 3)
        store.open(place(0))
        bridge.hold = true
        const before = bridge.called("window").length
        for (let i = 0; i < 20; ++i)
            bridge.event("changed", place(0))
        compare(bridge.called("window").length, before + 1)
        bridge.release()
        compare(bridge.called("window").length, before + 2)
    }

    function test_slow_calls_get_over_a_minute() {
        store.accept(place(0))
        store.leave(place(1))
        store.openChat("one", "a", "@z", () => {})
        for (const method of ["accept_invite", "leave", "open_chat"])
            verify(bridge.called(method)[0].timeout > 60000, method)
    }

    function test_send() {
        store.open(place(0))
        store.send("hi", null)
        compare(store.pendingSends.length, 0)
        compare(store.messages.count, 1)
    }

    function test_unanswered_send_is_repeated_with_the_same_request() {
        store.open(place(0))
        bridge.failures = { act: "unavailable" }
        store.send("hi", null)
        compare(store.pendingSends[0].state, "waiting")
        tryCompare(store.pendingSends[0], "state", "failed", 2000)
        compare(sends().length, 3)
        bridge.failures = {}
        store.sendAgain(store.pendingSends[0])
        compare(new Set(sends().map(a => a.request)).size, 1)
        compare(store.pendingSends.length, 0)
    }

    function test_no_repeat_after_the_adapter_restarted() {
        store.open(place(0))
        bridge.hold = true
        store.send("hi", null)
        bridge.hold = false
        bridge.adapterList = [bridge.adapter("one", "not_running"), bridge.adapter("two")]
        bridge.event("adapters_changed")
        bridge.adapterList = [bridge.adapter("one"), bridge.adapter("two")]
        bridge.event("adapters_changed")
        bridge.failures = { act: "unavailable" }
        bridge.release()
        compare(store.pendingSends[0].state, "failed")
        verify(store.mayDuplicate(store.pendingSends[0]))
        wait(100)
        compare(sends().length, 1)
    }

    function test_a_refused_send_keeps_the_text() {
        store.open(place(0))
        bridge.failures = { act: "not_possible" }
        store.send("keep me", null)
        compare(store.pendingSends[0].state, "failed")
        compare(store.pendingSends[0].text, "keep me")
        compare(sends().length, 1)
    }

    function test_read_only_when_seen() {
        bridge.fill("x", 2)
        bridge.chatList = [bridge.chat("one", "x", 2)]
        bridge.event("conversations_changed")
        const marks = () => bridge.called("act").length
        store.atBottom = false
        store.open(place(0))
        store.atBottom = false
        store.seen(1000)
        compare(marks(), 0)
        store.atBottom = true
        store.chatShown = false
        store.seen(2000)
        compare(marks(), 0)
        store.chatShown = true
        compare(marks(), 0, "not until it is seen")
        store.seen(3000)
        store.seen(4000)
        compare(marks(), 1)
        compare(JSON.parse(bridge.called("act")[0].args[1]), { type: "mark_read", key: "x1" })
    }

    function test_coming_back_reads_again() {
        store.open(place(0))
        store.seen(1000)
        const before = bridge.called("window").length
        store.seen(2000)
        compare(bridge.called("window").length, before)
        store.seen(60000)
        compare(bridge.called("window").length, before + 1)
    }

    // --- connecting ---

    function register(requester, contract) {
        bridge.infos = { three: Object.assign(bridge.adapter("three").info, contract ? { contract: contract } : {}) }
        bridge.intentRequested("r1", "chat.adapter.register", { module: "three" }, requester)
    }

    function test_confirmed_adapter_is_connected() {
        register("three_ui")
        compare(store.confirm.refusal, "")
        compare(bridge.called("connect_adapter").length, 0)
        compare(bridge.responses.length, 0)
        store.answerConfirm(true)
        compare(bridge.called("connect_adapter")[0].args, ["three"])
        compare(bridge.responses, [{ id: "r1", ok: true, data: {}, error: "" }])
    }

    function test_saying_no_connects_nothing() {
        register("three_ui")
        store.answerConfirm(false)
        compare(bridge.called("connect_adapter").length, 0)
        compare(bridge.responses[0].error, "cancelled")
    }

    function test_refused_data() {
        return [
            { tag: "another app asks", requester: "mallory_ui", contract: "" },
            { tag: "another version", requester: "three_ui", contract: "0.2.0" },
        ]
    }

    function test_refused(data) {
        register(data.requester, data.contract)
        verify(store.confirm.refusal !== "")
        compare(bridge.responses[0].ok, false)
        store.answerConfirm(true)
        compare(bridge.called("connect_adapter").length, 0)
        compare(bridge.responses.length, 1)
    }

    function test_a_second_request_waits_for_no_one() {
        register("three_ui")
        bridge.intentRequested("r2", "chat.adapter.register", { module: "four" }, "four_ui")
        compare(bridge.responses, [{ id: "r2", ok: false, data: null, error: "failed" }])
        compare(store.confirm.module, "three")
    }

    function test_add_account_leads_to_the_same_confirmation() {
        bridge.infos = { three: bridge.adapter("three").info }
        store.addAccount()
        compare(bridge.requests[0].intent, "chat.account.add")
        bridge.requests[0].done({ ok: true, data: { module: "three" }, error: "" })
        compare(store.confirm.module, "three")
        compare(store.confirm.requester, null)
        store.answerConfirm(true)
        compare(bridge.called("connect_adapter").length, 1)
        compare(bridge.responses.length, 0)
    }

    function test_add_account_of_a_connected_adapter_asks_nothing() {
        store.addAccount()
        bridge.requests[0].done({ ok: true, data: { module: "one" }, error: "" })
        compare(store.confirm, null)
    }

    function test_reconnect_comes_back_only_once_the_settings_app_is_shown() {
        store.showWait = 60000
        bridge.adapterList = [bridge.adapter("one", "not_running")]
        bridge.event("adapters_changed")
        store.startReconnect()
        bridge.adapterList = [bridge.adapter("one")]
        bridge.event("adapters_changed")
        wait(200)
        compare(bridge.requests.length, 1)
        store.shown = false
        tryCompare(bridge.requests, "length", 2)
        compare(bridge.requests[1].params.app, "hurdling_cats_ui")
    }

    function test_reconnect_launches_each_in_turn_then_comes_back() {
        bridge.adapterList = [bridge.adapter("one", "not_running"), bridge.adapter("two", "not_running")]
        bridge.event("adapters_changed")
        store.startReconnect()
        const apps = () => bridge.requests.map(r => r.params.app)
        compare(apps(), ["one_ui"])
        bridge.adapterList = [bridge.adapter("one"), bridge.adapter("two", "not_running")]
        bridge.event("adapters_changed")
        tryCompare(bridge.requests, "length", 2)
        compare(apps(), ["one_ui", "two_ui"])
        // The second never starts.
        tryCompare(store, "reconnect", null, 2000)
        compare(apps(), ["one_ui", "two_ui", "hurdling_cats_ui"])
        compare(store.notReconnected, ["two"])
    }
}
