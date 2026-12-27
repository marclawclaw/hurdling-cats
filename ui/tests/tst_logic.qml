import QtQuick
import QtTest

import "../qml/HurdlingCats/logic.js" as Logic

TestCase {
    name: "Logic"

    function test_contract_versions() {
        verify(Logic.compatible("0.1.9"))
        for (const v of ["0.2.0", "1.1.0", "1", "", "0.10.0"])
            verify(!Logic.compatible(v), v)
    }

    function test_hostile_text_cannot_reorder_or_break_a_line() {
        compare(Logic.clean("a\u202eb\nc\u0007"), "ab c")
        compare(Logic.clean("a\nb", true), "a\nb")
        verify(Logic.cut("x".repeat(30000)).length < 21000)
    }

    function test_replies_from_the_bridge() {
        compare(Logic.reply(JSON.stringify('{"ok":3}')).ok, 3)
        compare(Logic.reply(JSON.stringify('{"ok":null}')).ok, null)
        compare(Logic.reply(JSON.stringify('{"error":{"code":"not_found","message":"m"}}')).error.code, "not_found")
        // The bridge's own errors mean the hub did not answer.
        compare(Logic.reply('{"error":"timeout","module":"x"}').error.code, "unavailable")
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
}
