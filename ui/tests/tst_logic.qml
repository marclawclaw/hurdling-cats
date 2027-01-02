import QtQuick
import QtTest

import "../qml/HurdlingCats/logic.js" as Logic

TestCase {
    name: "Logic"

    function test_contract_versions() {
        verify(Logic.compatible("0.8.9"))
        for (const v of ["0.6.0", "1.7.0", "1", "", "0.70.0"])
            verify(!Logic.compatible(v), v)
    }

    function test_only_admin() {
        const person = (me, role, can) => ({ address: "@x", me: me, role: role, can: can || [] })
        const me = person(true, "admin")
        const bob = person(false, "member", ["set_role", "remove"])
        verify(Logic.onlyAdmin([me, bob]))
        verify(!Logic.onlyAdmin([me]), "alone")
        verify(!Logic.onlyAdmin([me, bob, person(false, "admin")]), "another admin")
        verify(!Logic.onlyAdmin([person(true, "member"), bob]), "not an admin")
        verify(!Logic.onlyAdmin([me, person(false, "member", ["remove"])]), "nobody can be made one")
        // From an adapter of before there were roles.
        verify(!Logic.onlyAdmin([{ address: "@me", me: true }, { address: "@b", me: false }]))
    }

    function test_several_accounts_can_be_told_apart() {
        const account = (id, name, more) => Object.assign({ id: id, address: id, name: name }, more)
        const lengthy = "a2a5fa09" + "0".repeat(50) + "989d60"
        const all = [account("@a", "Fry"), account(lengthy, "Fry", { temporary: true }), account("@c", null)]
        compare(all.map(a => Logic.accountLabel(all, a, "P")), ["Fry @a · P", "Fry a2a5fa09…989d60 · throwaway · P", "@c · P"])
        compare(Logic.accountLabel(all.slice(0, 1), all[0], "P"), "Fry · P")
        const adapters = [{ module: "m", accounts: all }]
        compare(Logic.accountTag(adapters, { module: "m", account: "@a" }), "Fry @a")
        compare(Logic.accountTag(adapters, { module: "m", account: "gone" }), "")
    }

    function test_what_leaving_does() {
        const chat = (kind, state, leaving) => ({ conversation: { kind: kind, state: { type: state }, leaving: leaving } })
        verify(Logic.keptWhenLeft(chat("group", "joined", "kept")))
        verify(Logic.keptWhenLeft(chat("group", "read_only", "kept")))
        verify(!Logic.keptWhenLeft(chat("group", "ended", "kept")))
        verify(!Logic.keptWhenLeft(chat("group", "invited", "kept")))
        verify(!Logic.keptWhenLeft(chat("group", "joined", undefined)))
        verify(!Logic.canLeave(chat("direct", "joined", "none")))
        verify(Logic.canLeave(chat("direct", "ended", "none")))
        verify(Logic.canLeave(chat("direct", "joined", undefined)))
        compare(Logic.leaveLabel(chat("group", "joined")), "Leave group…")
        compare(Logic.leaveLabel(chat("direct", "joined")), "Leave…")
        compare(Logic.leaveLabel(chat("group", "ended")), "Delete chat…")
        compare(new Set(["kept", "forgotten", "gone"].map(l => Logic.leaveNote(chat("group", "joined", l)))).size, 3)
    }

    function test_hostile_text_cannot_reorder_or_break_a_line() {
        compare(Logic.clean("a\u202eb\nc\u0007"), "ab c")
        compare(Logic.clean("a\nb", true), "a\nb")
        verify(Logic.cut("x".repeat(30000)).length < 21000)
    }

    function test_replies_from_the_backend() {
        compare(Logic.reply('{"ok":3}').ok, 3)
        compare(Logic.reply('{"ok":null}').ok, null)
        compare(Logic.reply('{"error":{"code":"not_found","message":"m"}}').error.code, "not_found")
        // The backend's own error means the hub did not answer.
        compare(Logic.reply('{"error":"unavailable"}').error.code, "unavailable")
        compare(Logic.reply("nonsense").error.code, "failed")
    }

    function test_a_tab_basecamp_moved_away_is_not_on_screen() {
        const view = { width: 1496, height: 932 }
        const window = { x: 92, y: 33 }
        verify(Logic.onScreen({ x: 92, y: 33 }, window, view))
        verify(!Logic.onScreen({ x: -1904, y: -1423 }, window, view))
    }

    ListModel { id: model }

    function keys() {
        const out = []
        for (let i = 0; i < model.count; ++i)
            out.push(model.get(i).key)
        return out.join("")
    }

    function test_sync_inserts_moves_updates_and_removes() {
        const key = x => x[0]
        Logic.sync(model, ["a1", "b1", "c1"], key)
        compare(keys(), "abc")
        Logic.sync(model, ["c1", "a2", "d1"], key)
        compare(keys(), "cad")
        compare(model.get(1).json, "\"a2\"")
        Logic.sync(model, [], key)
        compare(model.count, 0)
    }

    function test_sync_ends_at_what_was_asked_whatever_came_before() {
        const key = x => x[0]
        let seed = 7
        const random = n => (seed = seed * 16807 % 2147483647) % n
        for (let round = 0; round < 60; ++round) {
            const pool = "abcdefghij".split("")
            const want = []
            for (let n = random(10); n > 0; --n)
                want.push(pool.splice(random(pool.length), 1)[0] + random(3))
            Logic.sync(model, want, key)
            compare(keys(), want.map(key).join(""))
            for (let i = 0; i < want.length; ++i)
                compare(model.get(i).json, JSON.stringify(want[i]))
        }
        Logic.sync(model, [], key)
    }

    // --- names ---

    readonly property string long_: "a2a5fa0912345678901234567890123456789012345678901234567890989d60"

    function chat(id, more, mark) {
        return { place: { module: "m", account: "a", conversation: id }, protocol: "Matrix",
                 mark: Object.assign({ pinned: false, muted: false, name: null }, mark),
                 conversation: Object.assign({ id: id, name: id, kind: "direct", peer: null, state: { type: "joined" }, unread: 0,
                     mentions: 0, unread_threads: 0, marked_unread: false, activity_ms: 1, preview: "hey" }, more) }
    }

    function test_titles() {
        compare(Logic.title(chat("Bob", { peer: "@b" })), "Bob")
        compare(Logic.title(chat("Bob", {}, { name: "Bobby" })), "Bobby")
        compare(Logic.title(chat("", { peer: long_ })), "a2a5fa09…989d60")
        compare(Logic.title(chat("", { peer: "@fry:example.org" })), "@fry:example.org")
        compare(Logic.title(chat("", { kind: "group" })), "Unnamed group")
        compare(Logic.title(chat("", { kind: "channel" })), "Unnamed channel")
        compare(Logic.title(chat("", {})), "Unnamed chat")
    }

    function test_a_name_people_chose_has_the_address_beside_it() {
        const names = Logic.names([{ module: "m", address: "@bob", name: "Bobby" }])
        compare(Logic.person({ address: "@bob", name: "Robert" }, "m", names), { name: "Bobby", address: "" })
        compare(Logic.person({ address: "@bob", name: "Robert" }, "n", names), { name: "Robert", address: "@bob" })
        compare(Logic.person({ address: long_, name: null }, "m", names), { name: "a2a5fa09…989d60", address: "" })
        compare(Logic.person({ address: "@me", name: "x", me: true }, "m", names).name, "You")
    }

    function test_invisible_names_are_no_names() {
        compare(Logic.clean("a\u200fb\u200e\u061c"), "ab")
        for (const blank of ["  ", "\u200b", "\u3164 \u2060"]) {
            compare(Logic.title(chat("x", { name: blank, peer: "@bob" })), "@bob")
            compare(Logic.person({ address: "@bob", name: blank, me: false }, "m", {}), { name: "@bob", address: "" })
        }
        compare(Logic.named("👩‍🚀 "), "👩‍🚀")
    }

    function test_nobody_else_is_you() {
        for (const name of ["You", " you", "Y\u200bou"])
            compare(Logic.person({ address: "@eve", name: name, me: false }, "m", {}).name, "@eve")
    }

    function test_nobody_gives_themselves_the_mark() {
        for (const name of ["Eve ✓", "✅ Eve", "Eve ✔️", "☑Eve", "Eve 🗸"]) {
            compare(Logic.person({ address: "@eve", name: name, me: false }, "m", {}).name, "Eve")
            compare(Logic.title(chat("x", { name: name, peer: "@eve" })), "Eve")
        }
        compare(Logic.person({ address: "@eve", name: "✅", me: false }, "m", {}).name, "@eve")
        // It means nothing beside a group, and a name that you gave is yours.
        compare(Logic.title(chat("x", { name: "Done ✓", kind: "group" })), "Done ✓")
        compare(Logic.title(chat("x", { peer: "@eve" }, { name: "Mum ✓" })), "Mum ✓")
    }

    function test_a_chat_named_like_a_property_is_listed() {
        for (const name of ["constructor", "__proto__", "toString"]) {
            const rows = Logic.chatRows(made([chat("x", { name: name }), chat("y", { name: name })]), options())
            compare(rows.map(r => r.title), [name, name])
        }
    }

    function test_an_ended_chat_with_something_for_us_stays_in_sight() {
        const old = more => chat("g", Object.assign({ kind: "group", state: { type: "ended", value: "" } }, more))
        const types = (c, o) => Logic.chatRows(made([c]), Object.assign(options(), o)).map(r => r.type)
        compare(types(old({})), ["earlier"])
        compare(types(old({ mentions: 1 })), ["chat"])
        compare(types(old({ unread_threads: 1 })), ["chat"])
        const failed = {}
        failed[Logic.key(old({}).place)] = true
        compare(types(old({}), { failed: failed }), ["chat"])
    }

    function test_a_person_looks_the_same_everywhere() {
        const names = Logic.names([{ module: "m", address: "@bob", name: "Zed" }])
        const tint = (address, name) => Logic.personFace({ address: address, name: name, me: false }, "m", names).tint
        compare(tint("@bob", "Robert"), tint("@bob", null))
        compare(Logic.chatFace(chat("x", { name: "Robert", peer: "@bob" })).tint, tint("@bob", "Robert"))
        compare(Logic.chatFace(chat("after a restart", { peer: "@bob" }, { name: "Zed" })), Logic.personFace({ address: "@bob" }, "m", names))
        // Somebody else who takes the name keeps their own colour.
        const others = "abcdefgh".split("").map(c => tint("@" + c, "Robert"))
        verify(others.some(t => t !== tint("@bob", "Robert")))
        compare(others, "abcdefgh".split("").map(c => tint("@" + c, null)))
        compare(Logic.personFace({ address: "@me", me: true }, "m", names).tint, -1)
    }

    function test_places_and_people_have_their_own_shapes() {
        const face = more => Logic.chatFace(chat("x", more))
        compare(["direct", "group", "channel"].map(k => face({ kind: k }).shape), ["person", "place", "place"])
        compare(face({ kind: "group", name: "Cats" }).tint, face({ kind: "group", name: "Dogs" }).tint)
        // What we say for want of a name is not one.
        compare(["", "  "].map(n => face({ kind: "group", name: n }).letter), ["", ""])
        compare(Logic.spaceFace(space("zoo", [])).letter, "Z")
        const used = new Set()
        for (let i = 0; i < 100; ++i)
            used.add(Logic.chatFace(chat("g" + i, { kind: "group" })).tint)
        compare([...used].sort(), [0, 1, 2, 3, 4, 5, 6, 7])
    }

    function test_the_letter_of_a_name_data() {
        return [["@bob", "B"], ["", ""], ["👩‍🚀", ""], ["Émile", "É"], ["E\u0301mile", "É"], ["#general", "G"], ["+61 400", "6"], ["🚀 crew", "C"],
                ["李雷", "李"], ["𠮷野", "𠮷"], ["ßeta", "S"], ["\u3164x", "X"], ["\u202e[x]", "X"], ["…—!", ""], ["\ud83d", ""]]
            .map((d, i) => ({ tag: i + " " + d[0], name: d[0], letter: d[1] }))
    }

    function test_the_letter_of_a_name(d) {
        compare(Logic.face("seed", d.name, "person").letter, d.letter)
    }

    function test_a_row_marks_what_its_line_tells() {
        const ended = { state: { type: "ended", value: "" } }, invited = { state: { type: "invited" } }
        const k = Logic.key(chat("x").place)
        const on = v => { const o = {}; o[k] = v; return o }
        const row = (more, o) => { const r = Logic.chatRows(made([chat("x", more)]), options(o))[0]; return [r.mark, r.line] }
        compare(row({}), ["", "hey"])
        compare(row(ended), ["ended", "Ended"])
        compare(row(invited), ["invited", "hey"])
        compare(row(ended, { drafts: new Map([[k, { text: "yo" }]]) }), ["draft", "Draft: yo"])
        compare(row(invited, { drafts: new Map([[k, { text: "yo" }]]), failed: on(true) }), ["failed", "Not sent"])
    }

    // --- badges ---

    function test_badges_data() {
        const b = (tag, more, muted, text, tone, bold, tab) => ({ tag, more, muted, text, tone, bold, tab })
        return [
            b("direct", { unread: 2, mentions: 2 }, false, "2", "orange", true, true),
            b("group", { kind: "group", unread: 2 }, false, "2", "grey", true, true),
            b("channel", { kind: "channel", unread: 2 }, false, "", "", true, false),
            b("mention in a group", { kind: "group", unread: 5, mentions: 1 }, false, "@1", "orange", true, true),
            b("mention in a channel", { kind: "channel", unread: 5, mentions: 1 }, false, "@1", "orange", true, true),
            b("only threads", { kind: "group", unread_threads: 2 }, false, "2", "thread", false, false),
            b("marked", { marked_unread: true }, false, "", "dot", true, true),
            b("marked with a count", { unread: 1, mentions: 1, marked_unread: true }, false, "1", "orange", true, true),
            b("invited", { state: { type: "invited" } }, false, "", "dot", false, true),
            b("muted direct", { unread: 2, mentions: 2 }, true, "2", "grey", false, false),
            b("muted group", { kind: "group", unread: 2 }, true, "2", "grey", false, false),
            b("muted group, mentioned", { kind: "group", unread: 2, mentions: 1 }, true, "@1", "orange", false, false),
            b("muted channel", { kind: "channel", unread: 2 }, true, "", "", false, false),
            b("many", { unread: 340, mentions: 340 }, false, "99+", "orange", true, true),
            b("quiet", {}, false, "", "", false, false),
        ]
    }

    function test_badges(d) {
        const l = chat("x", d.more, { muted: d.muted })
        const b = Logic.badge(l, d.muted)
        compare([b.text, b.tone, b.bold], [d.text, d.tone, d.bold])
        compare(Logic.counts(l, false), d.tab)
    }

    // --- the list ---

    function made(conversations, spaces, adapters) {
        return Logic.index({ conversations: conversations, spaces: spaces || [], names: {}, previews: true, now: 1000,
                             adapters: adapters || [{ module: "m", accounts: [{ id: "a", address: "@me", name: "fry" }] }] })
    }

    function options(more) {
        return Object.assign({ selected: "", drafts: new Map(), failed: {}, filter: { unread: false, account: "" }, open: {}, closed: {},
                               expanded: {} }, more)
    }

    function titles(rows) { return rows.map(r => r.title) }

    function space(id, sections, mark) {
        return { module: "m", account: "a", protocol: "Matrix", mark: Object.assign({ pinned: false, muted: false, name: null }, mark),
                 space: { id: id, name: id, sections: sections } }
    }

    function test_order_of_chats() {
        const rows = Logic.chatRows(made([
            chat("old", { activity_ms: 1 }), chat("new", { activity_ms: 9 }), chat("pinned", {}, { pinned: true }),
            chat("invite", { kind: "group", state: { type: "invited" } }),
            chat("in a space", { kind: "channel" }), chat("alone", { kind: "channel", activity_ms: 5 }),
            chat("pinned channel", { kind: "channel", activity_ms: 0 }, { pinned: true }),
            chat("to join", { kind: "channel", state: { type: "joinable" } }),
        ], [space("s", [{ name: null, conversations: ["in a space", "pinned channel", "to join"] }])]), options())
        compare(titles(rows), ["invite", "pinned", "pinned channel", "new", "alone", "old"])
        compare(rows[0].line, "hey")
    }

    function test_one_row_for_each_person() {
        const ended = (id, at, more) => chat(id, Object.assign({ name: id, peer: "@bob", activity_ms: at,
                                                                 state: { type: "ended", value: "restart" } }, more))
        let rows = Logic.chatRows(made([ended("one", 1), ended("two", 2)]), options())
        compare(titles(rows), ["two", "Earlier chats (1)"])
        compare(rows[0].line, "Ended")
        rows = Logic.chatRows(made([ended("one", 1), ended("two", 2), chat("live", { peer: "@bob" })]), options({ expanded: { earlier: true } }))
        compare(titles(rows), ["live", "Earlier chats (2)", "two", "one"])
        // Pinned goes with the person, so it doesn't bring the old ones back; unread does.
        rows = Logic.chatRows(made([Object.assign(ended("one", 1), { mark: { pinned: true, muted: false, name: null } }),
                                    ended("two", 2, { unread: 1 }), chat("live", { peer: "@bob" }, { pinned: true })]), options())
        compare(titles(rows), ["live", "two", "Earlier chats (1)"])
        const group = chat("g", { kind: "group", state: { type: "ended", value: "" } })
        compare(titles(Logic.chatRows(made([group]), options())), ["Earlier chats (1)"])
    }

    function test_an_earlier_chat_is_found() {
        const e = (id, at, peer) => chat(id, { peer: peer, activity_ms: at, state: { type: "ended", value: "" } })
        const all = [e("one", 1, "@bob"), e("two", 2, "@bob"), e("else", 3, "@eve"), chat("live", { peer: "@bob" })]
        compare(Logic.earlier(all[3], all).place.conversation, "two")
        compare(Logic.earlier(all[1], all).place.conversation, "one")
        compare(Logic.earlier(all[0], all), null)
    }

    function test_only_a_picture_of_sane_size_is_an_icon() {
        const icon = text => Logic.protocols([{ module: "m", info: { protocol: "P", icon: text } }], url => url).m.icon
        compare(icon("A".repeat(3000) + "=="), "data:image/png;base64," + "A".repeat(3000) + "==")
        compare([undefined, "", "a b", "A\n", "<svg/>", "A".repeat(16385)].map(icon), ["", "", "", "", "", ""])
    }

    function test_the_account_is_named_only_where_it_tells_something() {
        const one = { module: "m", accounts: [{ id: "a", address: "@me", name: "fry" }] }
        const two = { module: "m", accounts: [one.accounts[0], { id: "b", address: "@work", name: null }] }
        const line = adapters => Logic.chatRows(made([chat("x")], [], adapters), options())[0].line
        compare(line([one]), "hey")
        compare(line([one, { module: "n", accounts: [] }]), "hey")
        compare(line([two]), "fry · hey")
    }

    function test_same_titles_are_told_apart() {
        const rows = Logic.chatRows(made([chat("1", { name: "Alice", peer: "@a" }), chat("2", { name: "Alice", peer: "@b" }), chat("Bob")]), options())
        compare(rows.map(r => r.extra), ["@a", "@b", ""])
    }

    function test_filters() {
        const x = made([chat("quiet"), chat("loud", { unread: 1, mentions: 1 }), chat("muted", { unread: 1, mentions: 0, kind: "group" }, { muted: true })])
        compare(titles(Logic.chatRows(x, options({ filter: { unread: true, account: "" } }))), ["loud"])
        compare(Logic.chatRows(x, options({ filter: { unread: false, account: '["m","z"]' } })).length, 0)
        // The open chat stays while it is read.
        compare(titles(Logic.chatRows(x, options({ filter: { unread: true, account: "" }, selected: '["m","a","quiet"]' }))), ["quiet", "loud"])
    }

    // --- spaces ---

    function tree(more, mark) {
        const c = (id, m) => chat(id, Object.assign({ kind: "channel" }, m))
        return Logic.spaceRows(made([c("general", { mentions: 1, unread: 3 }), c("random", { unread: 2 }), c("nix"),
                                     c("a", { state: { type: "joinable" } }), c("b", { state: { type: "joinable" } })],
            [space("zoo", [{ name: null, conversations: ["general", "random", "a"] }, { name: "Eng", conversations: ["nix", "b"] }], mark),
             space("Art", [])]), options(more))
    }
    readonly property string zoo: '["m","a","zoo"]'

    function test_a_closed_space_shows_only_what_calls() {
        const rows = tree({})
        compare(titles(rows), ["Art", "zoo", "general"])
        compare([rows[1].badge.text, rows[1].bold], ["@1", true])
        compare(titles(tree({ selected: '["m","a","nix"]' })), ["Art", "zoo", "general", "nix"])
    }

    function test_an_open_space() {
        const open = {}
        open[zoo] = true
        compare(titles(tree({ open: open })), ["Art", "zoo", "general", "random", "Eng", "nix", "2 more to join"])
        const rows = tree({ open: open, expanded: open, closed: { '["m","a","zoo","Eng"]': true } })
        compare(titles(rows), ["Art", "zoo", "general", "random", "Eng", "2 more to join", "a", "b"])
        verify(rows[6].grey)
    }

    function test_a_muted_space_is_quiet_and_a_pinned_one_first() {
        const rows = tree({}, { muted: true, pinned: true })
        compare(titles(rows), ["zoo", "general", "Art"])
        compare([rows[0].badge.text, rows[0].bold, rows[1].bold], ["", false, false])
    }

    function test_tab_numbers_count_chats() {
        const channels = [chat("c1", { kind: "channel", unread: 3, mentions: 2 }), chat("c2", { kind: "channel", unread: 9 })]
        const all = [chat("d", { unread: 7, mentions: 7 }), chat("i", { kind: "group", state: { type: "invited" } })].concat(channels)
        const sections = [{ name: null, conversations: ["c1", "c2"] }]
        compare(Logic.tabCounts(made(all, [space("s", sections), space("t", sections)])), { chats: 2, spaces: 1 })
        compare(Logic.tabCounts(made(all, [space("s", sections, { muted: true })])), { chats: 2, spaces: 0 })
    }

    // --- search ---

    function test_search_covers_both_tabs() {
        const x = made([chat("Xavier Alp"), chat("Alp"), chat("ice", { kind: "channel" }), chat("Bob", { peer: "@alp" }),
                        chat("gone", { name: "Alp", state: { type: "ended", value: "" } })],
                       [space("Alps", [{ name: null, conversations: ["ice"] }])])
        const rows = Logic.searchRows(x, options(), " alp ")
        compare(titles(rows), ["Chats", "Alp", "Xavier Alp", "Bob", "Channels", "ice", "Spaces", "Alps", "Earlier chats", "Alp"])
        compare(rows[5].extra, "Alps")
        // Not what was written.
        compare(Logic.searchRows(x, options(), "hey").length, 0)
    }

    function test_an_unknown_address_can_be_written_to() {
        const x = made([chat("Bob")])
        const rows = Logic.searchRows(x, options(), "@zoe:example.org")
        compare([rows.length, rows[0].type, rows[0].address], [1, "start", "@zoe:example.org"])
        compare(Logic.searchRows(x, options(), "two words here").length, 0)
        compare(Logic.searchRows(x, options(), "zoe").length, 0)
    }

    function shown(text, query) {
        return Logic.marked(Logic.piece(text, Logic.words(query)))
    }

    function test_found_words_are_bold_data() {
        const lengthy = "one two three four five six seven eight nine ten eleven twelve"
        return [
            { tag: "case and accents", text: "Le Café est fermé", query: "CAFE ferme", html: "Le <b>Café</b> est <b>fermé</b>" },
            { tag: "accents of their own", text: "Cafe\u0301 noir", query: "café", html: "<b>Cafe\u0301</b> noir" },
            { tag: "a letter that becomes two", text: "İstanbul'da", query: "istanbul", html: "<b>İstanbul</b>'da" },
            { tag: "in the middle", text: lengthy, query: "ten", html: "…eight nine <b>ten</b> eleven twelve" },
            { tag: "over each other", text: "concatenate", query: "cat ten caten", html: "con<b>caten</b>ate" },
            { tag: "lines", text: "a\n\n  b\tc", query: "b", html: "a <b>b</b> c" },
            { tag: "markup", text: "<img src='x'> & <b>cat</b> &lt;", query: "cat",
              html: "…src='x'&gt; &amp; &lt;b&gt;<b>cat</b>&lt;/b&gt; &amp;lt;" },
            { tag: "markup that is found", text: "a <b>", query: "<b>", html: "a <b>&lt;b&gt;</b>" }]
    }

    function test_found_words_are_bold(d) {
        compare(shown(d.text, d.query), d.html)
    }

    // --- messages ---

    readonly property double noon: new Date(2026, 11, 21, 12, 0).getTime()

    function msg(key, minutes, from, body) {
        return { key: key, timestamp_ms: noon + minutes * 60000, sender: { address: from, name: null, me: from === "me" },
                 body: body || { type: "text", value: { plain: key } }, sent: from === "me" ? { type: "accepted" } : null }
    }

    function arranged(messages, newFrom) {
        return Logic.arrange(messages, { now: noon + 86400000, newFrom: newFrom || "" })
    }

    function test_messages_are_grouped() {
        const rows = arranged([msg("a", 0, "x"), msg("b", 4, "x"), msg("c", 10, "x"), msg("d", 11, "y"), msg("e", 1500, "y"), msg("f", 1501, "me")])
        compare(rows.map(r => r.first), [true, false, true, true, true, true])
        compare(rows.map(r => r.day), ["Yesterday", "", "", "", "Today", ""])
        compare(rows.map(r => r.newestMine), [false, false, false, false, false, true])
        compare(Logic.day(noon, noon + 5 * 86400000), "Mon 21 December")
        compare(Logic.day(noon, noon + 300 * 86400000), "Mon 21 December 2026")
    }

    function test_the_new_line_starts_a_group() {
        const rows = arranged([msg("a", 0, "x"), msg("b", 1, "x")], "b")
        verify(rows[1].isNew && rows[1].first)
        const all = [msg("a", 0, "x"), msg("b", 1, "me"), msg("c", 2, "x")]
        compare(Logic.firstNew(all, "a"), "c")
        compare(Logic.firstNew(all, ""), "a")
        compare(Logic.firstNew(all, "c"), "")
    }

    function test_events_and_locked_messages_fold() {
        const joined = { type: "notice", value: "x joined" }, locked = { type: "locked" }
        const rows = arranged([msg("a", 0, "x", joined), msg("b", 1, "x"), msg("c", 2, "x", joined), msg("d", 3, "y", joined),
                               msg("e", 4, "x", locked), msg("f", 5, "y", locked), msg("g", 6, "y", locked), msg("h", 7, "y")])
        compare(rows.map(r => r.type), ["message", "message", "events", "locked", "message"])
        compare(rows[2].messages.length, 2)
        compare(rows[3].last, "g")
        // Never across the line that says what is new.
        compare(arranged([msg("a", 0, "x", joined), msg("b", 1, "x", joined), msg("c", 2, "x", joined)], "c").map(r => r.type),
                ["events", "message"])
    }

    function test_send_states_say_only_what_is_new() {
        const says = (type, newest) => Logic.sentLabel({ type: type, value: { retry: true } }, newest).text
        compare(["accepted", "delivered", "handed_off"].map(t => says(t, false)), ["", "", ""])
        compare(["accepted", "delivered", "handed_off"].map(t => says(t, true)), ["Sent", "Delivered", "Sent, arrival not confirmed"])
        compare(says("failed", false), "Not sent")
        verify(Logic.sentLabel({ type: "failed", value: { retry: true } }, false).retry)
        compare(Logic.sentLabel(null, true).text, "")
    }

    function test_only_a_message_that_arrived_looks_so() {
        const icon = type => Logic.sentLabel({ type: type }, true).icon
        compare(icon("accepted"), icon("handed_off"))
        for (const type of ["accepted", "handed_off", "queued", "failed", "new to us"]) {
            verify(icon(type) !== "", type)
            verify(icon(type) !== icon("delivered"), type)
        }
    }

    function test_troubles() {
        const a = (state, accounts) => ({ module: "m", state: state, info: { protocol: "Matrix" }, accounts: accounts.map((t, i) => (
            { id: "" + i, address: "@" + i, name: null, state: { type: t, value: "why" } })) })
        const texts = l => Logic.troubles(l).map(t => t.text)
        compare(texts([a("not_running", []), a("incompatible", [])]), ["Matrix isn't running", "Matrix needs an update"])
        compare(texts([a("running", ["online"]), a("running", ["offline"])]), ["Matrix: offline"])
        compare(texts([a("running", ["connecting", "attention"])]), ["Matrix (@0): connecting…", "Matrix (@1) needs attention"])
    }

    // --- links into this app ---

    function test_only_links_that_make_sense_are_taken() {
        const good = { protocol: "P", address: "@zoe", name: "Zoë" }
        const link = p => Logic.link("chat.contact.add", p)
        compare(Logic.readLink(link(good)), { intent: "chat.contact.add", to: "@zoe", protocol: "P", name: "Zoë" })
        compare(Logic.asked("chat.contact.add", { protocol: "P", address: "@zoe" }).name, "")
        compare(Logic.asked("chat.contact.add", Object.assign({}, good, { name: "x".repeat(500) })).name.length, 60)
        for (const bad of [{}, { protocol: "P" }, { address: "@zoe" }, { protocol: "P", address: 5 }, { protocol: "P", address: " " },
                           { protocol: "\u200b", address: "@zoe" }, { protocol: "P", address: "@zoe\u202e" }, { protocol: "P", address: "x".repeat(9000) }])
            compare([Logic.asked("chat.contact.add", bad), Logic.readLink(link(bad))], [null, null], JSON.stringify(bad))
        for (const text of ["", "@zoe", "basecamp://intent/chat.contact.add", "basecamp://intent/chat.contact.add?p=!!", "basecamp://intent/chat.contact.add?p=abcd",
                            Logic.link("toString", good), "https://x.example/?" + link(good), link(good) + "&p=x"])
            compare(Logic.readLink(text), null, text)
    }

    // --- what survives quitting ---

    function test_only_what_fits_is_kept_and_messages_go_first() {
        const message = { request: "r", state: "failed", note: "no", place: { module: "m", account: "a", conversation: "c" },
                          text: "small", replyTo: null, chat: "c", parent: null, run: "3" }
        const lengthy = "é".repeat(300000)
        const made = Logic.toKeep(new Map([["a", { text: lengthy }], ["b", { text: lengthy }], ["c", { text: "short" }]]), { k: [message] })
        compare(made.all, false)
        const back = Logic.fromKept(made.text)
        compare(Object.keys(back.drafts), ["a", "c"])
        compare([back.outbox.length, back.outbox[0].text, back.outbox[0].note], [1, "small", "no"])
        verify(made.text.length * 3 <= 1 << 20)
        compare(Logic.toKeep(new Map([["a", { text: lengthy }]]), {}).all, true)
    }

    function test_how_long_messages_stay() {
        compare([1, 30, 60, 90, 300, 3600, 28800, 86400, 604800, 2419200].map(Logic.span),
                ["1 second", "30 seconds", "1 minute", "90 seconds", "5 minutes", "1 hour", "8 hours", "1 day", "1 week", "4 weeks"])
        compare(Logic.spans(300).length, Logic.spans(0).length)
        compare(Logic.spans(7200).slice(2, 6), [300, 3600, 7200, 28800])
        compare(Logic.vanishing({ disappears: null }), "")
        compare(Logic.vanishing({ disappears: { after_s: 60, at_ms: null } }), "Disappears 1 minute after you read it")
        compare(Logic.vanishing({ disappears: { after_s: 60, at_ms: 5000 } }), "Disappears " + Logic.fullTime(5000))
    }

    function test_nothing_kept_is_nothing() {
        compare(Logic.fromKept(""), { drafts: {}, outbox: [] })
        compare(Logic.fromKept("null"), { drafts: {}, outbox: [] })
    }
}
