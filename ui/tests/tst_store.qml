import QtQuick
import QtTest

import "../qml/HurdlingCats"
import "../qml/HurdlingCats/logic.js" as Logic

TestCase {
    name: "Store"

    property var bridge
    property var store

    Component { id: bridges; FakeBridge {} }
    Component { id: stores; Store { retryDelay: 20; launchWait: 100; showWait: 100; listPause: 0; forgetAfter: 50 } }

    function init() {
        bridge = createTemporaryObject(bridges, this)
        bridge.adapterList = [bridge.adapter("one"), bridge.adapter("two")]
        bridge.chatList = [bridge.chat("one", "x"), bridge.chat("two", "y")]
        store = createTemporaryObject(stores, this, { bridge: bridge })
    }

    function place(i) { return bridge.chatList[i].place }
    function key(i) { return store.main.rows.get(i).key }
    function sends() { return bridge.called("act").map(c => JSON.parse(c.args[1])).filter(a => a.type.indexOf("send") === 0) }

    function test_what_waits_for_a_backend_that_stops_gets_an_answer() {
        bridge.hold = true
        const replies = []
        store.call("people", [], r => replies.push(r.error.code))
        bridge.viewModuleReadyChanged("hurdling_cats_ui", false)
        store.call("people", [], r => replies.push(r.error.code))
        compare(replies, ["unavailable", "unavailable"])
        bridge.hold = false
        bridge.release()
        compare(replies.length, 2)
        bridge.viewModuleReadyChanged("hurdling_cats_ui", true)
        store.call("people", [], r => replies.push(r.ok))
        compare(replies.length, 3)
    }

    function test_window_is_newest_first_and_grows_backwards() {
        bridge.fill("x", 120)
        store.open(place(0))
        compare(store.main.messages.length, 50)
        compare(key(0), "x119")
        compare(store.main.older, "more")
        store.main.loadOlder()
        store.main.loadOlder()
        compare(store.main.messages.length, 120)
        compare(key(119), "x0")
        compare(store.main.older, "start")
        const asked = bridge.called("window").length
        store.main.loadOlder()
        compare(bridge.called("window").length, asked)
    }

    function test_history_that_is_gone_is_said() {
        bridge.fill("x", 2)
        bridge.olderAtStart = { x: "gone" }
        store.open(place(0))
        compare(store.main.older, "gone")
    }

    function test_change_reads_everything_loaded_again() {
        bridge.fill("x", 500)
        store.open(place(0))
        for (let i = 0; i < 6; ++i)
            store.main.loadOlder()
        compare(store.main.messages.length, 350)
        bridge.history.x[160].body = { type: "deleted" }
        bridge.history.x.push(bridge.message("new", "hello", false))
        bridge.event("changed", place(0))
        compare(key(0), "new")
        verify(store.main.messages.length >= 351)
        const edited = []
        for (let i = 0; i < store.main.messages.length; ++i)
            if (key(i) === "x160")
                edited.push(JSON.parse(store.main.rows.get(i).json).message.body.type)
        compare(edited, ["deleted"])
        verify(bridge.called("window").every(c => c.args[2] <= 200))
    }

    function adapterSays(state, accounts) {
        const a = bridge.adapter("one", state)
        bridge.adapterList = [Object.assign(a, { accounts: a.accounts.slice(0, accounts) }), bridge.adapter("two")]
        bridge.event("adapters_changed")
    }

    function test_a_removed_account_takes_its_open_chat_along() {
        bridge.fill("x", 3)
        store.open(place(0))
        adapterSays("running", 0)
        compare(store.adapter("one").accounts.length, 0)
        compare(store.selected, null)
        compare(store.main.messages.length, 0)
    }

    // An adapter that starts again may not know its accounts yet.
    function test_an_account_that_is_not_known_yet_keeps_its_open_chat() {
        store.open(place(0))
        adapterSays("not_running", 1)
        adapterSays("not_running", 0)
        adapterSays("running", 0)
        compare(store.adapter("one").accounts.length, 0)
        verify(store.selected)
        adapterSays("running", 1)
        verify(store.selected)
    }

    function test_a_late_window_does_not_land_in_another_chat() {
        bridge.fill("x", 3)
        bridge.fill("y", 1)
        bridge.hold = true
        store.open(place(0))
        store.open(place(1))
        bridge.release()
        compare(store.main.messages.length, 1)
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
        store.openChat("one", "a", "@z", "", () => {})
        store.createGroup("one", "a", "Cats", () => {})
        store.invite(place(0), ["@z"], () => {})
        store.manage(place(0), { type: "rename", name: "Cats" }, "")
        for (const method of ["accept_invite", "leave", "open_chat", "create_group", "invite", "manage"])
            verify(bridge.called(method)[0].timeout > 60000, method)
    }

    function test_a_chat_that_is_left_closes_unless_it_stays_to_be_read() {
        bridge.chatList = [bridge.chat("one", "x"), bridge.group("one", "g")]
        bridge.event("conversations_changed")
        store.open(place(1))
        store.leave(place(1))
        compare(store.selectedKey, Logic.key(place(1)))
        compare(store.current.conversation.state.type, "ended")
        store.leave(place(1))
        compare(store.selected, null)
        store.open(place(0))
        store.leave(place(0))
        compare(store.selected, null)
    }

    function test_a_change_to_a_group_shows_as_on_its_way_until_it_shows() {
        const group = bridge.group("one", "g")
        bridge.chatList = [group]
        bridge.memberList = [bridge.member("@me", "admin"), bridge.member("@bob", "member", ["set_role", "remove"])]
        bridge.event("conversations_changed")
        store.open(group.place)
        store.showPanel("details")
        compare(store.members.length, 2)
        bridge.hold = true
        store.manage(group.place, { type: "set_inviters", who: "admins" }, "")
        store.manage(group.place, { type: "remove", address: "@bob" }, "")
        compare(store.changing(group.place, "set_inviters").length, 1)
        compare(store.changing(group.place, "remove")[0].address, "@bob")
        // The hub took both, and nothing was read again yet.
        bridge.release()
        compare(store.current.conversation.inviters, "everyone")
        compare(store.changing(group.place, "set_inviters").length, 1)
        compare(store.changing(group.place, "remove").length, 1)
        while (bridge.held.length)
            bridge.release()
        compare(store.current.conversation.inviters, "admins")
        compare(store.members.length, 1)
        for (const type of ["set_inviters", "remove"])
            compare(store.changing(group.place, type).length, 0)
    }

    function test_a_change_that_fails_says_why_and_is_over() {
        const group = bridge.group("one", "g")
        bridge.chatList = [group]
        bridge.event("conversations_changed")
        bridge.failures = { manage: "failed" }
        const said = [], over = []
        const note = text => said.push(text), end = (key, change, ok) => over.push(ok)
        store.noticed.connect(note)
        store.managed.connect(end)
        store.manage(group.place, { type: "rename", name: "Cats" }, "Couldn't rename it")
        store.noticed.disconnect(note)
        store.managed.disconnect(end)
        compare(said, ["Couldn't rename it: no"])
        compare(over, [false])
        compare(store.changing(group.place, "rename").length, 0)
    }

    function test_send() {
        store.open(place(0))
        store.send(store.main, "hi", null)
        compare(store.main.pending.length, 0)
        compare(store.main.messages.length, 1)
    }

    function test_unanswered_send_is_repeated_with_the_same_request() {
        store.open(place(0))
        bridge.failures = { act: "unavailable" }
        store.send(store.main, "hi", null)
        compare(store.main.pending[0].state, "waiting")
        tryCompare(store.main.pending[0], "state", "failed", 2000)
        compare(sends().length, 3)
        bridge.failures = {}
        store.sendAgain(store.main.pending[0])
        compare(new Set(sends().map(a => a.request)).size, 1)
        compare(store.main.pending.length, 0)
    }

    function test_no_repeat_after_the_adapter_restarted() {
        store.open(place(0))
        bridge.hold = true
        store.send(store.main, "hi", null)
        bridge.hold = false
        bridge.adapterList = [bridge.adapter("one", "not_running"), bridge.adapter("two")]
        bridge.event("adapters_changed")
        bridge.adapterList = [bridge.adapter("one"), bridge.adapter("two")]
        bridge.event("adapters_changed")
        bridge.failures = { act: "unavailable" }
        bridge.release()
        compare(store.main.pending[0].state, "failed")
        verify(store.mayDuplicate(store.main.pending[0]))
        wait(100)
        compare(sends().length, 1)
    }

    function test_a_refused_send_keeps_the_text() {
        store.open(place(0))
        bridge.failures = { act: "not_possible" }
        store.send(store.main, "keep me", null)
        compare(store.main.pending[0].state, "failed")
        compare(store.main.pending[0].text, "keep me")
        compare(sends().length, 1)
    }

    function marks(type) {
        return bridge.called("act").map(c => JSON.parse(c.args[1])).filter(a => a.type === (type || "mark_read"))
    }

    // As the view does every quarter of a second, with `key` the newest on screen.
    function look(key, from, to) {
        store.main.newestShown = key
        for (let t = from; t <= to; t += 250)
            store.seen(t)
    }

    function unread(n) {
        bridge.chatList[0].conversation.unread = n
        bridge.event("conversations_changed")
    }

    function test_read_only_when_seen_for_a_second() {
        bridge.fill("x", 3)
        unread(3)
        store.open(place(0))
        look("", 1000, 2000)
        compare(marks().length, 0, "not on screen")
        look("x1", 2250, 2750)
        compare(marks().length, 0, "not long enough")
        look("x1", 3000, 6000)
        compare(marks(), [{ type: "mark_read", key: "x1" }])
        look("x2", 6250, 9000)
        compare(marks().length, 2)
        compare(marks()[1].key, "x2")
        // Scrolling back up reads nothing again.
        look("x0", 9250, 12000)
        compare(marks().length, 2)
    }

    function test_what_flashed_by_is_not_read() {
        bridge.fill("x", 3)
        unread(3)
        store.open(place(0))
        look("x0", 1000, 1000)
        look("x2", 2000, 2000)
        compare(marks()[0].key, "x0")
    }

    function test_the_app_hidden_in_between_starts_the_second_again() {
        bridge.fill("x", 3)
        unread(3)
        store.open(place(0))
        look("x2", 1000, 1000)
        store.unseen()
        look("x2", 2000, 2000)
        compare(marks().length, 0)
    }

    function test_reading_can_be_left_to_the_person() {
        store.setUi({ markRead: false })
        bridge.fill("x", 3)
        unread(3)
        store.open(place(0))
        look("x2", 1000, 5000)
        compare(marks().length, 0)
        store.send(store.main, "hi", null)
        compare(marks().length, 1, "sending reads")
    }

    function test_marked_unread_stays_until_opened_again() {
        bridge.fill("x", 3)
        store.open(place(0))
        store.markUnread(bridge.chatList[0])
        compare(marks("mark_unread"), [{ type: "mark_unread", on: true }])
        bridge.chatList[0].conversation.marked_unread = true
        bridge.event("conversations_changed")
        look("x2", 1000, 5000)
        compare(marks().length, 0)
        store.open(place(0))
        compare(marks("mark_unread")[1], { type: "mark_unread", on: false })
    }

    function test_opening_a_chat_marked_unread_takes_the_mark_away() {
        bridge.chatList[0].conversation.marked_unread = true
        bridge.event("conversations_changed")
        store.open(place(0))
        compare(marks("mark_unread"), [{ type: "mark_unread", on: false }])
    }

    function test_a_chat_marked_unread_without_a_number_opens_at_its_first_new_message() {
        bridge.fill("x", 150)
        bridge.readTo = { x: "x20" }
        bridge.chatList[0].conversation.marked_unread = true
        bridge.event("conversations_changed")
        store.open(place(0))
        compare(store.main.newFrom, "x21")
        bridge.readTo = { x: "x149" }
        store.open(null)
        store.open(place(0))
        compare(store.main.newFrom, "", "marked by the person, with nothing new in it")
    }

    function test_a_mark_set_elsewhere_is_read_away_when_seen() {
        bridge.fill("x", 3)
        store.open(place(0))
        bridge.chatList[0].conversation.marked_unread = true
        bridge.event("conversations_changed")
        look("x2", 1000, 5000)
        compare(marks().length, 1)
    }

    function test_mark_as_read_from_a_row_reads_the_newest() {
        bridge.fill("x", 3)
        store.markRead(bridge.chatList[0])
        const asked = bridge.called("window")[0].args
        compare([asked[1], asked[2]], ["", 1])
        compare(marks(), [{ type: "mark_read", key: "x2" }])
    }

    function test_mark_as_read_waits_for_messages_that_are_still_loading() {
        bridge.fill("x", 3)
        const said = []
        store.noticed.connect(text => said.push(text))
        bridge.failures = { window: "unavailable" }
        store.markRead(bridge.chatList[0])
        tryVerify(() => bridge.called("window").length >= 2)
        compare(marks(), [])
        compare(said, [])
        bridge.failures = ({})
        tryVerify(() => marks().length === 1)
        compare(marks(), [{ type: "mark_read", key: "x2" }])
    }

    function test_the_new_line_is_where_reading_stopped() {
        bridge.fill("x", 60)
        bridge.readTo = { x: "x29" }
        unread(30)
        store.open(place(0))
        compare(store.main.newFrom, "x30")
        unread(0)
        bridge.readTo = { x: "x59" }
        bridge.event("changed", place(0))
        compare(store.main.newFrom, "x30", "until the chat is left")
        store.open(place(1))
        store.open(place(0))
        compare(store.main.newFrom, "")
    }

    function test_more_new_than_a_window_can_be_loaded_back_to() {
        bridge.fill("x", 900)
        bridge.readTo = { x: "x99" }
        unread(800)
        store.open(place(0))
        compare(store.main.messages.length, 200)
        compare(store.main.farNew, 800)
        let found = false
        store.main.firstNewFound.connect(() => found = true)
        store.main.goToFirst()
        verify(found)
        compare(store.main.newFrom, "x100")
        compare(store.main.farNew, 0)
    }

    // --- searching messages ---

    function search(text) {
        store.search.delay = 0
        store.search.retryDelay = 1
        store.query = text
        tryCompare(store.search, "phase", "done")
        return store.search.found.map(f => JSON.parse(f.chat)[2] + ": " + f.messages.map(m => m.key).join(" "))
    }

    function asked() { return bridge.called("window").map(c => [JSON.parse(c.args[0]).conversation, c.args[1], c.args[2]]) }

    function test_messages_are_found_by_all_words_in_any_order() {
        const say = (key, body) => Object.assign(bridge.message(key, "", false), { body: body })
        const text = s => ({ type: "text", value: { plain: s, html: null } })
        bridge.history = { x: [say("a", text("The café is open")), say("b", text("OPEN the door\nat the Cafe")), say("c", text("open")),
                               say("d", { type: "media", value: { kind: "image/png", name: "cafe-open.png", media: "m" } }),
                               say("i", { type: "media", value: { kind: "image", name: "1.jpg", caption: "Café, still\nopen", image: null } }),
                               say("e", { type: "deleted" }), say("f", { type: "locked" }), say("g", { type: "unsupported", value: "open cafe" }),
                               say("h", { type: "notice", value: "open cafe" })] }
        compare(search("open CAFÉ"), ["x: i d b a"])
        compare(search("nothing"), [])
    }

    function test_the_latest_chats_are_searched_one_call_at_a_time() {
        const list = []
        for (let i = 0; i < 55; ++i)
            list.push(Object.assign(bridge.chat("one", "c" + i)))
        list.forEach((c, i) => c.conversation.activity_ms = i)
        list[54].conversation.state = { type: "invited" }
        list[53].conversation.state = { type: "joinable" }
        bridge.chatList = list
        bridge.event("conversations_changed")
        bridge.hold = true
        store.search.delay = 0
        store.query = "text"
        for (let i = 0; i < 50; ++i) {
            tryVerify(() => bridge.held.length > 0)
            wait(0)
            compare(bridge.held.length, 1)
            compare(store.search.searched, i)
            bridge.release()
        }
        tryCompare(store.search, "phase", "done")
        const chats = asked().map(a => a[0])
        compare([chats.length, chats[0], chats[49]], [50, "c52", "c3"])
    }

    function test_the_newest_500_are_read_once_for_all_letters() {
        bridge.fill("x", 700)
        compare(search("text 20"), ["x: x620 x520 x420 x320 x220 x209 x208 x207 x206 x205 x204 x203 x202 x201 x200"])
        compare(asked(), [["x", "", 200], ["x", "x500", 200], ["x", "x300", 100], ["y", "", 200]])
        compare(search("text 207"), ["x: x207"])
        compare(search("text 199"), [])
        compare(asked().length, 4)
        // What arrives meanwhile is found too.
        bridge.history.x.push(bridge.message("new", "text 207", false))
        bridge.chatList[0].conversation.activity_ms = 2
        bridge.event("conversations_changed")
        compare(search("207"), ["x: new x207"])
        const before = asked().length
        store.query = ""
        compare([store.search.phase, store.search.found.length], ["idle", 0])
        search("207")
        compare(asked().length, before + 4, "nothing was kept")
    }

    function test_a_dropped_search_says_nothing() {
        bridge.fill("x", 3)
        bridge.hold = true
        store.search.delay = 0
        store.query = "text"
        tryVerify(() => bridge.held.length === 1)
        store.query = "tex"
        wait(20)
        compare(bridge.held.length, 1, "the next waits for the call under way")
        store.query = ""
        bridge.release()
        wait(20)
        compare([store.search.phase, store.search.found.length, bridge.held.length], ["idle", 0, 0])
        // One letter is no search.
        store.query = "t"
        wait(20)
        compare([store.search.phase, bridge.held.length], ["idle", 0])
    }

    function test_chats_that_cannot_be_searched_are_counted() {
        bridge.fill("x", 300)
        bridge.fill("y", 3)
        // The older ones of x never come.
        bridge.failing = (method, args) => method === "window" && args[1] !== "" ? "unavailable" : ""
        compare(search("text 2").length, 2)
        compare([store.search.of, store.search.failed, store.search.partly], [2, 0, 1])
        const note = () => JSON.parse(store.rows.get(store.rows.count - 1).json).title
        compare(note(), "Searched the newest 500 messages of 2 chats, 1 of them only in part")
        store.query = ""
        bridge.failing = (method, args) => method === "window" && JSON.parse(args[0]).conversation === "x" ? "failed" : ""
        compare(search("text 2"), ["y: y2"])
        compare(note(), "Searched the newest 500 messages of 1 chat. 1 chat couldn't be searched")
    }

    function test_a_search_waits_for_messages_that_are_still_loading() {
        bridge.fill("x", 300)
        let n = 0
        bridge.failing = (method, args) => method === "window" && ++n % 3 ? "unavailable" : ""
        compare(search("text 30"), ["x: x230 x130 x30"])
        compare(store.search.partly, 0)
    }

    function test_searching_marks_nothing_as_read() {
        bridge.fill("x", 300)
        unread(3)
        search("text")
        look("", 1000, 5000)
        compare(bridge.called("act").length, 0)
    }

    function test_going_to_a_message_reads_only_what_was_shown() {
        bridge.fill("x", 450)
        bridge.readTo = { x: "x439" }
        unread(10)
        let reached = ""
        store.main.reached.connect(key => reached = key)
        bridge.hold = true
        store.goTo(place(0), "x30")
        for (let i = 0; i < 3; ++i) {
            tryVerify(() => bridge.held.length > 0)
            compare(reached, "")
            // The newest messages are on screen on the way there.
            look(i ? "x449" : "", 1000 + 3000 * i, 3000 + 3000 * i)
            bridge.release()
        }
        tryVerify(() => reached === "x30")
        bridge.hold = false
        look("x34", 20000, 24000)
        compare(marks(), [], "these were read before")
        // In among the new ones, those before them were not shown.
        store.goTo(place(0), "x445")
        compare(reached, "x445")
        look("x446", 30000, 34000)
        compare(marks(), [])
        look("x449", 35000, 38000)
        compare(marks(), [{ type: "mark_read", key: "x449" }])
    }

    function test_an_answer_to_a_found_message_leaves_what_was_passed_over_unread() {
        bridge.fill("x", 40)
        bridge.readTo = { x: "x19" }
        unread(20)
        store.goTo(place(0), "x5")
        tryCompare(store.main, "marked", "x5")
        look("x9", 1000, 3000)
        store.send(store.main, "late answer", "x5")
        // The app went down to the newest, not the person.
        look("x39", 4000, 8000)
        compare(marks(), [])
        // Some of them on screen don't tell that the first ones were.
        store.main.oldestShown = "x25"
        look("x39", 8500, 8800)
        compare(marks(), [])
        // Back where the new ones start, and down through them.
        look("x19", 9000, 12000)
        look("x30", 13000, 16000)
        compare(marks(), [{ type: "mark_read", key: "x30" }])
    }

    function test_an_answer_to_a_found_message_reads_the_new_ones_that_are_on_screen_with_it() {
        bridge.fill("x", 40)
        bridge.readTo = { x: "x35" }
        unread(4)
        store.goTo(place(0), "x5")
        tryCompare(store.main, "marked", "x5")
        store.send(store.main, "late answer", "x5")
        compare(marks(), [])
        store.main.oldestShown = "x30"
        look("x39", 4000, 8000)
        compare(marks(), [{ type: "mark_read", key: "x39" }])
    }

    function test_going_to_a_message_leaves_the_mark_of_unread() {
        bridge.fill("x", 3)
        bridge.chatList[0].conversation.marked_unread = true
        bridge.event("conversations_changed")
        store.goTo(place(0), "x1")
        compare(bridge.called("act").length, 0)
        store.markUnread(bridge.chatList[0])
        store.goTo(place(0), "x0")
        look("x2", 1000, 5000)
        compare(marks(), [])
        compare(marks("mark_unread"), [{ type: "mark_unread", on: true }])
    }

    function test_a_message_that_is_gone_is_said_so() {
        bridge.fill("x", 300)
        const said = []
        store.noticed.connect(text => said.push(text))
        store.goTo(place(0), "other")
        tryVerify(() => said.length)
        compare(said, ["That message is no longer there."])
        compare([store.main.target, store.main.messages.length], ["", 300])
    }

    function test_going_to_a_message_waits_for_those_still_loading() {
        bridge.fill("x", 300)
        let n = 0
        bridge.failing = (method, args) => method === "window" && args[1] !== "" && ++n % 3 ? "unavailable" : ""
        let reached = ""
        store.main.reached.connect(key => reached = key)
        store.goTo(place(0), "x10")
        tryVerify(() => reached === "x10")
        compare(store.main.error, "")
    }

    function test_new_ones_below_are_counted() {
        bridge.fill("x", 10)
        store.open(place(0))
        store.main.newestShown = "x9"
        compare(store.main.newBelow, 0)
        store.main.newestShown = "x4"
        bridge.history.x.push(bridge.message("n1", "a", false), bridge.message("n2", "b", true), bridge.message("n3", "c", false))
        bridge.event("changed", place(0))
        compare(store.main.newBelow, 2)
        store.main.newestShown = "n3"
        compare(store.main.newBelow, 0)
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

    // --- the list ---

    function rows() {
        const out = []
        for (let i = 0; i < store.rows.count; ++i)
            out.push(JSON.parse(store.rows.get(i).json))
        return out
    }

    function test_events_read_the_list_once_in_a_while() {
        store.listPause = 200
        const reads = () => bridge.called("conversations").length
        const before = reads()
        for (let i = 0; i < 50; ++i)
            bridge.event("conversations_changed")
        compare(reads(), before + 1)
        tryVerify(() => reads() === before + 2)
        wait(300)
        compare(reads(), before + 2)
    }

    function test_a_failed_send_and_a_draft_show_on_the_row() {
        store.drafts.set(JSON.stringify(["two", "a", "y"]), { text: "later", replyTo: null })
        store.open(place(0))
        verify(rows().some(r => r.line === "Draft: later"))
        bridge.failures = { act: "not_possible" }
        store.send(store.main, "x", null)
        compare(rows().find(r => r.title === "Chat x").line, "Not sent")
        store.discard(store.main.pending[0])
        verify(rows().every(r => r.line !== "Not sent"))
    }

    function test_what_the_hub_keeps_comes_back() {
        const s = bridge.space("one", "s", { "": ["c"] })
        bridge.spaceList = [s]
        bridge.uiState = JSON.stringify({ tab: "spaces", open: { '["one","a","s"]': true } })
        store = createTemporaryObject(stores, this, { bridge: bridge })
        compare(store.ui.tab, "spaces")
        compare(rows()[0].open, true)
        compare(store.ui.markRead, true)
        store.toggleUi("open", rows()[0].id)
        tryVerify(() => bridge.called("set_ui_state").length === 1)
        compare(JSON.parse(bridge.uiState).open, {})
    }

    function test_nothing_is_kept_before_it_was_read() {
        bridge.failures = { ui_state: "unavailable" }
        store = createTemporaryObject(stores, this, { bridge: bridge })
        store.setUi({ tab: "spaces" })
        wait(700)
        compare(bridge.called("set_ui_state").length, 0)
    }

    // --- what survives quitting ---

    // The app and its adapters end, without a last word, and start again.
    function restart() {
        store.bridge = null
        store.destroy()
        bridge.hold = false
        bridge.held = []
        bridge.sentRequests = {}
        bridge.calls = []
        store = createTemporaryObject(stores, this, { bridge: bridge })
    }

    function kept() { return JSON.parse(bridge.kept || '{"drafts":{},"outbox":[]}') }
    function unsent(i) { return store.outbox[JSON.stringify(Object.values(place(i)))] || [] }
    function draft(i, text) { store.setDraft(JSON.stringify(Object.values(place(i))), { text: text, replyTo: null }) }

    function test_a_draft_survives_quitting() {
        store.open(place(0))
        for (const text of ["l", "la", "lat", "late", "later"])
            draft(0, text)
        tryVerify(() => bridge.kept.indexOf("later") > 0, 1000)
        compare(bridge.called("set_kept").length, 1, "not for every key")
        restart()
        compare(rows().find(r => r.title === "Chat x").line, "Draft: later")
        compare(rows().find(r => r.title === "Chat y").mark, "")
    }

    function test_a_draft_is_written_at_once_when_the_app_is_hidden() {
        draft(0, "later")
        verify(bridge.kept.indexOf("later") < 0)
        store.unseen()
        verify(bridge.kept.indexOf("later") > 0)
    }

    function test_the_last_words_before_quitting_are_written_down() {
        draft(0, "later")
        Qt.application.aboutToQuit()
        verify(bridge.kept.indexOf("later") > 0)
    }

    function test_a_message_that_failed_comes_back_and_waits_for_the_person() {
        store.open(place(0))
        bridge.failures = { act: "not_possible" }
        store.send(store.main, "keep me", "m1")
        const request = sends()[0].request
        bridge.failures = {}
        restart()
        compare(rows().find(r => r.title === "Chat x").line, "Not sent")
        store.open(place(0))
        wait(100)
        compare(sends().length, 0, "not by itself")
        const back = store.main.pending[0]
        compare([back.text, back.note, back.state], ["keep me", "Not sent: no", "failed"])
        verify(store.mayDuplicate(back))
        store.sendAgain(back)
        compare(sends(), [{ type: "send", text: "keep me", reply_to: "m1", request: request, run: "one 0", image: null }])
        restart()
        compare(unsent(0), [])
    }

    function test_an_answer_to_a_message_that_is_gone_can_still_be_sent() {
        store.open(place(0))
        bridge.failures = { act: "not_found" }
        store.send(store.main, "yes!", "m1")
        verify(/can't be found.*without the quote/.test(unsent(0)[0].note), unsent(0)[0].note)
        bridge.failures = {}
        store.sendAgain(unsent(0)[0])
        compare(sends()[1].reply_to, null)
        compare(unsent(0).filter(e => e.state === "failed"), [])
    }

    function test_messages_come_back_in_the_order_they_were_written() {
        store.open(place(0))
        bridge.hold = true
        for (const text of ["one", "two", "three"])
            store.send(store.main, text, null)
        restart()
        compare(unsent(0).map(e => e.text), ["one", "two", "three"])
    }

    function test_a_message_under_way_when_the_app_closed_says_so() {
        store.open(place(0))
        bridge.hold = true
        store.send(store.main, "on its way", null)
        const request = sends()[0].request
        restart()
        const back = unsent(0)[0]
        compare([back.state, back.note, back.request],
                ["failed", "Closed while sending. It may or may not have been sent.", request])
        verify(store.mayDuplicate(back))
        // As long as nobody decides, it stays as it is.
        restart()
        compare(unsent(0)[0].note, back.note)
        store.discard(unsent(0)[0])
        restart()
        compare(unsent(0), [])
    }

    function test_trying_a_refused_message_again_may_have_sent_it() {
        store.open(place(0))
        bridge.failures = { act: "not_possible" }
        store.send(store.main, "hi", null)
        bridge.failures = {}
        bridge.hold = true
        store.sendAgain(store.main.pending[0])
        restart()
        compare(unsent(0)[0].note, "Closed while sending. It may or may not have been sent.")
    }

    function test_of_a_picture_the_words_and_the_name_survive_quitting() {
        const cat = { name: "cat.png", mime: "image/png", data: "QUJD", width: 2, height: 1 }
        store.open(place(0))
        bridge.failures = { act: "not_possible" }
        store.send(store.main, "my cat", null, cat)
        store.send(store.main, "", null, cat)
        store.setDraft(JSON.stringify(Object.values(place(1))), { text: "", replyTo: null, attached: cat })
        store.keep()
        bridge.failures = {}
        verify(bridge.kept.indexOf("QUJD") < 0, "too large to keep")
        // Twice, as nothing is there to take the name from the second time.
        for (let i = 0; i < 2; ++i) {
            restart()
            compare(unsent(0).map(Logic.lostNote), [". cat.png wasn't kept, so sent again, it goes without it.", ". cat.png wasn't kept."])
            compare(rows().find(r => r.title === "Chat y").line, "Draft: Attachment")
        }
        store.sendAgain(unsent(0)[0])
        compare([sends()[0].text, sends()[0].image], ["my cat", null])
    }

    function test_a_file_is_sent_as_one_and_its_name_survives_quitting() {
        const trip = { name: "trip.pdf", mime: "application/pdf", duration_ms: null, data: "QUJD" }
        store.open(place(0))
        store.send(store.main, "my trip", "m1", trip)
        const sent = sends()[0]
        compare(sent, { type: "send_file", text: "my trip", reply_to: "m1", request: sent.request, run: "one 0", file: trip })
        store.setDraft(JSON.stringify(Object.values(place(1))),
                       { text: "", replyTo: null, attached: Object.assign({}, trip, { duration_ms: 900 }) })
        store.keep()
        verify(bridge.kept.indexOf("QUJD") < 0, "too large to keep")
        restart()
        compare(rows().find(r => r.title === "Chat y").line, "Draft: Attachment")
    }

    function test_a_message_that_was_sent_is_not_offered_again() {
        store.open(place(0))
        store.send(store.main, "one", null)
        // Answered, and the chat doesn't show it yet.
        bridge.failures = { window: "unavailable" }
        store.send(store.main, "two", null)
        compare(store.main.pending[0].state, "sent")
        bridge.failures = {}
        compare(kept().outbox, [])
        restart()
        compare(unsent(0), [])
        compare(sends().length, 0)
    }

    function test_a_message_is_written_down_before_it_is_sent() {
        store.open(place(0))
        bridge.holdKept = true
        store.send(store.main, "hi", null)
        compare(sends().length, 0)
        bridge.holdKept = false
        bridge.release()
        compare(sends().length, 1)
        compare(JSON.parse(bridge.called("set_kept")[0].args[0]).outbox[0].text, "hi")
    }

    function test_a_message_is_sent_even_if_nothing_can_be_kept_data() {
        return [{ tag: "failed", method: "kept", code: "failed" }, { tag: "opening", method: "kept", code: "unavailable" },
                { tag: "full", method: "set_kept", code: "failed" }]
    }

    function test_a_message_is_sent_even_if_nothing_can_be_kept(data) {
        bridge.failures = { [data.method]: data.code }
        store = createTemporaryObject(stores, this, { bridge: bridge })
        store.open(place(0))
        store.send(store.main, "hi", null)
        compare(sends().length, 1)
        compare(store.keptIn === "opening" || store.keptWhy !== "", true)
        // Once it can be, what there is then is written.
        bridge.failures = {}
        draft(1, "later")
        if (data.code === "unavailable" || data.method === "set_kept")
            tryVerify(() => bridge.kept.indexOf("later") > 0)
    }

    function test_nothing_is_written_over_what_was_not_read() {
        bridge.kept = JSON.stringify({ outbox: [], drafts: {
            '["one","a","x"]': { text: "old x", replyTo: null, chat: '["one","a","x"]' },
            '["two","a","y"]': { text: "old y", replyTo: null, chat: '["two","a","y"]' } } })
        bridge.failures = { kept: "unavailable" }
        store = createTemporaryObject(stores, this, { bridge: bridge })
        store.open(place(0))
        draft(0, "new x")
        wait(600)
        compare(bridge.called("set_kept").length, 0)
        bridge.failures = {}
        tryVerify(() => bridge.called("set_kept").length === 1)
        compare(Object.values(kept().drafts).map(d => d.text).sort(), ["new x", "old y"])
    }

    function test_what_was_written_goes_with_the_account() {
        draft(0, "for x")
        draft(1, "for y")
        bridge.failures = { act: "not_possible" }
        store.open(place(0))
        store.send(store.main, "to x", null)
        adapterSays("not_running", 0)
        adapterSays("running", 0)
        adapterSays("running", 1)
        compare(kept().outbox.length, 1, "only not running")
        // An adapter that restarted unnoticed has no accounts for a moment.
        adapterSays("running", 0)
        adapterSays("running", 1)
        wait(80)
        compare(kept().outbox.length, 1, "it came back")
        adapterSays("running", 0)
        tryVerify(() => unsent(0).length === 0)
        compare(Object.values(kept().drafts).map(d => d.text), ["for y"])
        compare(kept().outbox, [])
    }

    // A throwaway account is gone with Basecamp, so nothing of it may be left on disk.
    function test_nothing_of_a_temporary_account_is_written_down() {
        bridge.adapterList[0].accounts[0].temporary = true
        bridge.event("adapters_changed")
        draft(0, "for x")
        draft(1, "for y")
        bridge.failures = { act: "not_possible" }
        store.open(place(0))
        store.send(store.main, "to x", null)
        store.setUi({ from: JSON.stringify(["one", "a"]) })
        tryVerify(() => bridge.uiState !== "")
        compare(JSON.parse(bridge.uiState).from, "")
        tryVerify(() => bridge.kept !== "")
        // Also once its adapter stopped.
        adapterSays("not_running", 0)
        store.keep()
        compare([Object.values(kept().drafts).map(d => d.text), kept().outbox], [["for y"], []])
        compare(unsent(0).length, 1, "still here")
        compare(store.ui.from, JSON.stringify(["one", "a"]))
    }

    function test_a_change_that_takes_long_shows_until_it_is_made() {
        const group = bridge.chatList[0]
        const change = { type: "remove", address: "@bob" }
        group.conversation.changing = [change]
        bridge.event("conversations_changed")
        compare(store.changing(group.place, "remove"), [change])
        compare(store.changing(group.place, "rename").length, 0)
        compare(store.changing(null, "remove").length, 0)
        group.conversation.changing = []
        bridge.event("conversations_changed")
        compare(store.changing(group.place, "remove").length, 0)
    }

    function test_what_was_written_goes_with_the_chat() {
        store.open(place(1))
        draft(1, "for y")
        store.open(place(0))
        store.openThread(bridge.message("m1", "ship it?", false))
        bridge.failures = { act: "not_possible" }
        store.send(store.thread, "in the thread", null)
        store.setDraft(store.thread.key, { text: "more", replyTo: null })
        draft(0, "for x")
        bridge.failures = { leave: "failed" }
        store.leave(place(0))
        store.unseen()
        compare(Object.keys(kept().drafts).length, 3, "still in it")
        bridge.failures = {}
        store.leave(place(0))
        compare(Object.values(kept().drafts).map(d => d.text), ["for y"])
        compare(kept().outbox, [])
    }

    function test_a_reply_lost_in_a_thread_is_found_again() {
        store.open(place(0))
        store.openThread(bridge.message("m1", "ship it?", false))
        bridge.failures = { act: "not_possible" }
        store.send(store.thread, "yes", null)
        bridge.failures = {}
        restart()
        store.open(place(0))
        compare(store.lostReplies.length, 1)
        store.openLost(store.lostReplies[0])
        compare(store.threadParent.key, "m1")
        compare(store.thread.pending[0].text, "yes")
    }

    function test_the_warning_stays_until_the_adapter_runs() {
        store.open(place(0))
        bridge.hold = true
        store.send(store.main, "hi", null)
        restart()
        adapterSays("not_running", 0)
        bridge.failures = { act: "unavailable" }
        store.sendAgain(unsent(0)[0])
        compare(unsent(0)[0].state, "failed")
        adapterSays("running", 1)
        verify(store.mayDuplicate(unsent(0)[0]))
    }

    function test_a_restart_while_it_is_written_down_is_warned_of_first() {
        store.open(place(0))
        bridge.failures = { act: "unavailable" }
        store.send(store.main, "hi", null)
        tryCompare(unsent(0)[0], "state", "failed", 2000)
        bridge.failures = {}
        verify(!store.mayDuplicate(unsent(0)[0]))
        bridge.holdKept = true
        store.sendAgain(unsent(0)[0])
        adapterSays("not_running", 0)
        adapterSays("running", 1)
        bridge.holdKept = false
        bridge.release()
        // Meant for the run that the person knew of, so the new one doesn't take it.
        compare(copies("hi"), 0)
        compare(unsent(0)[0].state, "failed")
        verify(store.mayDuplicate(unsent(0)[0]))
    }

    // --- people and ended chats ---

    function test_a_name_in_a_new_chat_goes_to_the_person() {
        store.openChat("one", "a", "@Z ", "Zoe", () => {})
        const made = bridge.chat("one", "with @Z ")
        made.conversation.peer = "@z"
        compare(bridge.called("name_person").length, 0)
        bridge.chatList = [made]
        bridge.event("conversations_changed")
        compare(bridge.called("name_person")[0].args, ["one", "@z", "Zoe"])
    }

    function test_an_ended_chat_goes_on_in_a_new_one() {
        bridge.chatList[0].conversation.peer = "@bob"
        bridge.chatList[0].conversation.state = { type: "ended", value: "over" }
        bridge.event("conversations_changed")
        store.open(place(0))
        store.drafts.set(store.selectedKey, { text: "half a thought", replyTo: null })
        bridge.hold = true
        store.continueChat(store.current)
        compare(store.waiting[store.selectedKey], "open_chat")
        bridge.hold = false
        bridge.release()
        compare(bridge.called("open_chat")[0].args, ["one", "a", "@bob"])
        compare(store.selected.conversation, "with @bob")
        compare(store.drafts.get(store.selectedKey).text, "half a thought")
    }

    // --- threads ---

    function question(thread) {
        const m = bridge.message("p", "who?", false)
        m.can = ["thread"]
        m.thread = thread || null
        return m
    }

    function test_a_thread_is_read_and_written_on_its_own() {
        bridge.history = { x: [question({ conversation: "t", count: 2, unread: 1, activity_ms: 5 })],
                           t: [bridge.message("t0", "me", false), bridge.message("t1", "me too", false)] }
        store.open(place(0))
        store.openThread(store.main.messages[0])
        compare(store.panel, "thread")
        compare(store.thread.messages.length, 2)
        store.thread.newestShown = "t1"
        for (let t = 1000; t < 4000; t += 250)
            store.seen(t)
        const read = bridge.called("act").filter(c => JSON.parse(c.args[1]).type === "mark_read")
        compare(read.length, 1)
        compare(JSON.parse(read[0].args[0]).conversation, "t")
        store.send(store.thread, "and me", null)
        compare(store.thread.messages.length, 3)
        compare(store.main.messages.length, 1)
        store.open(place(1))
        compare(store.panel, "")
        compare(store.thread.place, null)
    }

    function test_a_new_thread_starts_empty() {
        bridge.history = { x: [question()] }
        store.open(place(0))
        store.openThread(store.main.messages[0])
        compare(store.thread.place.conversation, "x/p")
        compare(store.thread.messages.length, 0)
    }

    function test_a_failed_reply_in_a_closed_thread_is_not_lost() {
        bridge.history = { x: [question()] }
        store.open(place(0))
        store.openThread(store.main.messages[0])
        bridge.failures = { act: "not_possible" }
        store.send(store.thread, "hm", null)
        compare(store.lostReplies.length, 0)
        store.closePanel()
        compare(store.lostReplies.length, 1)
        compare(rows().find(r => r.title === "Chat x").line, "Not sent")
    }

    // --- while an answer is on its way ---

    function test_a_repeat_does_not_wait_out_a_restart() {
        store.open(place(0))
        bridge.failures = { act: "unavailable" }
        store.send(store.main, "hi", null)
        compare(store.main.pending[0].state, "waiting")
        bridge.adapterList = [bridge.adapter("one", "not_running"), bridge.adapter("two")]
        bridge.event("adapters_changed")
        bridge.adapterList = [bridge.adapter("one"), bridge.adapter("two")]
        bridge.event("adapters_changed")
        tryCompare(store.main.pending[0], "state", "failed", 2000)
        verify(store.mayDuplicate(store.main.pending[0]))
        compare(sends().length, 1)
    }

    function copies(text) { return (bridge.history.x || []).filter(m => m.body.value.plain === text).length }

    function test_a_quick_restart_sends_nothing_twice_data() {
        return [{ tag: "heard of before the next try", early: true }, { tag: "heard of after all tries", early: false }]
    }

    // It was sent, the adapter stopped before it said so, and runs again before anyone looked.
    function test_a_quick_restart_sends_nothing_twice(data) {
        store.open(place(0))
        bridge.losesAnswers = true
        store.send(store.main, "hi", null)
        compare([store.main.pending[0].state, copies("hi")], ["waiting", 1])
        bridge.losesAnswers = false
        bridge.restartAdapter("one")
        bridge.adapterList = [bridge.adapter("one"), bridge.adapter("two")]
        if (data.early)
            bridge.event("adapters_changed")
        tryCompare(store.main.pending[0], "state", "failed", 2000)
        bridge.event("adapters_changed")
        compare(copies("hi"), 1)
        // Only the person, who was warned, sends it again.
        verify(store.mayDuplicate(store.main.pending[0]))
        store.sendAgain(store.main.pending[0])
        compare(copies("hi"), 2)
    }

    function test_what_is_written_before_the_account_is_there_goes_once_it_is() {
        store.open(place(0))
        adapterSays("not_running", 0)
        adapterSays("running", 0)
        store.send(store.main, "hi", null)
        compare(store.main.pending[0].state, "waiting")
        adapterSays("running", 1)
        tryVerify(() => store.main.pending.length === 0, 2000)
        compare(copies("hi"), 1)
    }

    function test_a_late_thread_does_not_take_the_place_of_another() {
        const other = bridge.message("o", "what?", false)
        other.thread = { conversation: "t", count: 1, unread: 0, activity_ms: 5 }
        bridge.history = { x: [question(), other] }
        store.open(place(0))
        bridge.hold = true
        store.openThread(store.main.messages[0])
        store.openThread(store.main.messages[1])
        bridge.hold = false
        bridge.release()
        compare(store.thread.place.conversation, "t")
        bridge.hold = true
        store.openThread(store.main.messages[0])
        store.closePanel()
        bridge.hold = false
        bridge.release()
        compare(store.panel, "", "closed meanwhile")
    }

    function test_a_lost_reply_is_reached_where_it_was_written() {
        bridge.history = { x: [question()] }
        store.open(place(0))
        store.openThread(store.main.messages[0])
        bridge.failures = { act: "unavailable" }
        store.retryDelay = 1
        store.send(store.thread, "hm", null)
        tryVerify(() => store.thread.pending[0].state === "failed")
        store.closePanel()
        store.openLost(store.lostReplies[0])
        compare(store.thread.pending[0].text, "hm")
        compare(store.threadParent.key, "p")
    }

    function test_a_new_chat_does_not_open_over_another() {
        store.open(place(0))
        bridge.hold = true
        store.message("one", "a", "@bob", null)
        store.open(place(1))
        bridge.hold = false
        bridge.release()
        compare(store.selected.conversation, "y")
    }

    function test_a_draft_moved_to_a_live_chat_replaces_none() {
        bridge.chatList[0].conversation.peer = "@bob"
        bridge.event("conversations_changed")
        const from = JSON.stringify(["one", "a", "x"]), to = JSON.stringify(["one", "a", "with @bob"])
        store.open(place(0))
        store.drafts.set(from, { text: "old", replyTo: null })
        store.drafts.set(to, { text: "already here", replyTo: null })
        store.continueChat(store.current)
        compare(store.drafts.get(to).text, "already here")
        compare(store.drafts.get(from).text, "old")
        // A quote stays behind: its message is not in the new chat.
        store.drafts.delete(to)
        store.drafts.set(from, { text: "old", replyTo: { key: "x1", sender: "Bob", preview: "" } })
        store.open(place(0))
        store.continueChat(store.current)
        compare([store.drafts.get(to).text, store.drafts.get(to).replyTo], ["old", null])
    }

    function test_a_send_that_ends_elsewhere_reads_nothing() {
        store.open(place(0))
        bridge.hold = true
        store.send(store.main, "hi", null)
        store.open(place(1))
        bridge.hold = false
        bridge.release()
        compare(sends().length, 1)
        compare(marks().length, 0)
    }

    function test_two_marks_in_a_row_both_stay() {
        store.open(place(0))
        bridge.hold = true
        store.setMark(store.titled, { pinned: true })
        store.setMark(store.titled, { muted: true })
        compare(JSON.parse(bridge.called("set_mark")[1].args[1]), { pinned: true, muted: true, name: null })
    }

    function test_a_mark_set_elsewhere_after_reading_is_read_away_too() {
        bridge.fill("x", 3)
        unread(3)
        store.open(place(0))
        look("x2", 1000, 3000)
        compare(marks().length, 1)
        unread(0)
        bridge.chatList[0].conversation.marked_unread = true
        bridge.event("conversations_changed")
        look("x2", 4000, 9000)
        compare(marks().length, 2)
    }

    function test_the_first_new_is_found_after_the_newest_was_read() {
        bridge.fill("x", 900)
        unread(500)
        bridge.readTo = { x: "x399" }
        store.open(place(0))
        bridge.readTo = { x: "x899" }
        store.main.goToFirst()
        compare(store.main.newFrom, "x400")
        compare(store.main.farNew, 0)
        compare(store.main.seeking, false)
    }

    function test_adapters_are_asked_for_again() {
        bridge.failures = { adapters: "unavailable" }
        store = createTemporaryObject(stores, this, { bridge: bridge })
        verify(!store.adaptersLoaded)
        bridge.failures = {}
        tryVerify(() => store.adaptersLoaded, 4000)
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
            { tag: "another version", requester: "three_ui", contract: "0.1.0" },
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
