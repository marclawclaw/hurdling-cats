import QtQuick
import QtTest

import "../qml/HurdlingCats"

TestCase {
    name: "Pictures"

    property var released: []
    property var asked: []
    property var pictures

    QtObject {
        id: hub
        function callSlow(method, args, done) { asked.push({ key: args[1], done: done }) }
    }
    QtObject {
        id: basecamp
        function sourceFor(url) { return url === "bad" ? "" : "image://" + url }
        function release(source) { released.push(source) }
    }
    Component { id: made; Pictures { store: hub; host: basecamp; most: 2 } }

    function init() {
        asked = []
        released = []
        pictures = createTemporaryObject(made, this)
    }

    function show(key) { pictures.show({ id: key, place: {}, key: key }) }
    function keys() { return asked.map(a => a.key) }

    function test_the_newest_come_first_and_two_at_once() {
        for (const k of ["a", "b", "c", "d"])
            show(k)
        tryVerify(() => asked.length === 2)
        compare(keys(), ["d", "c"])
        pictures.hide("b")
        asked[0].done({ ok: "1" })
        asked[1].done({ ok: "2" })
        compare(keys(), ["d", "c", "a"], "b is out of sight")
        compare(pictures.got.d, { source: "image://1", error: "" })
    }

    function test_what_was_seen_is_kept_for_a_while() {
        for (const k of ["a", "b", "c"]) {
            show(k)
            tryVerify(() => keys().indexOf(k) >= 0)
            asked[asked.length - 1].done({ ok: k === "c" ? "a" : k })
        }
        compare(Object.keys(pictures.got).length, 3, "all on screen")
        pictures.hide("a")
        compare(Object.keys(pictures.got), ["b", "c"])
        compare(released, [], "c has the same picture")
        pictures.hide("b")
        show("b")
        show("d")
        tryVerify(() => asked.length === 4)
        pictures.hide("c")
        asked[3].done({ ok: "d" })
        compare(Object.keys(pictures.got), ["b", "d"])
        compare(released, ["image://a"])
    }

    function test_a_failure_is_said_and_asked_again() {
        show("a")
        tryVerify(() => asked.length === 1)
        asked[0].done({ error: { code: "failed", message: "gone" } })
        compare(pictures.got.a.error, "gone")
        pictures.again("a")
        compare(pictures.got.a, undefined)
        tryVerify(() => asked.length === 2)
        asked[1].done({ ok: "bad" })
        verify(pictures.got.a.error !== "", "Basecamp refused it")
    }

    function test_one_of_ours_is_there_at_once() {
        pictures.show({ id: "draft", image: { mime: "image/png", data: "AA==" } })
        compare(pictures.got.draft.source, "image://data:image/png;base64,AA==")
        compare(asked.length, 0)
    }

    function test_an_icon_is_shown_through_basecamp_and_stays() {
        compare(pictures.icon("data:cat"), "image://data:cat")
        compare(pictures.icon("bad"), "")
        show("a")
        show("b")
        show("c")
        compare(released, [])
        pictures.host = null
        compare(pictures.icon("data:cat"), "", "nowhere to show it")
    }
}
