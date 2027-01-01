import QtQuick

// The microphone and the speakers, which the hub works: Basecamp gives no app either. One of each at a time.
Item {
    id: root

    required property var store
    // The composer that records, or null.
    property var recorder: null
    // {ms, most_ms, level, full} while it does.
    property var recording: null
    // The id of what plays, or "", and {ms, of_ms} of it.
    property string playing: ""
    property var at: null

    property int _asked: 0

    // For at most so many bytes.
    function record(who, most) {
        stop()
        recorder = who
        recording = { ms: 0, most_ms: 0, level: 0, full: false }
        store.call("record", [most], function (r) {
            if (r.ok === undefined)
                _lost(who, "Couldn't record: " + r.error.message)
        })
    }

    // `done` gets what was recorded, and isn't called if there is nothing.
    function finish(who, most, done) {
        if (recorder !== who)
            return
        _forget()
        store.call("recorded", [most], function (r) {
            if (r.ok !== undefined)
                done(r.ok)
            else
                store._failed("Couldn't record", r.error)
        })
    }

    function discard(who) {
        if (recorder !== who)
            return
        _forget()
        store.call("discard_recording", [], function () {})
    }

    // `what` is {place, key} for a message's recording, or {data} for one that we have. What plays already is stopped.
    function toggle(id, what) {
        if (playing === id)
            return stop()
        var asked = ++_asked
        playing = id
        at = null
        var done = function (r) {
            if (r.ok === undefined && asked === _asked) {
                playing = ""
                store._failed("Couldn't play it", r.error)
            }
        }
        if (what.data !== undefined)
            store.call("play_file", [what.data], done)
        else
            store.callSlow("play", [JSON.stringify(what.place), what.key], done)
    }

    function stop() {
        if (playing === "")
            return
        _asked++
        playing = ""
        at = null
        store.call("stop_playing", [], function () {})
    }

    function _forget() {
        recorder = null
        recording = null
    }

    function _lost(who, why) {
        if (recorder !== who)
            return
        _forget()
        store.noticed(why)
    }

    // The hub gives a recording up that nobody asks for.
    Timer {
        running: root.recorder !== null || root.playing !== ""
        interval: 150
        repeat: true
        onTriggered: {
            var who = root.recorder, asked = root._asked, began = root.at !== null
            root.store.call("sound", [], function (r) {
                if (r.ok === undefined)
                    return
                if (who && who === root.recorder) {
                    if (r.ok.recording)
                        root.recording = r.ok.recording
                    else if (root.recording.most_ms > 0)
                        root._lost(who, "The recording was stopped.")
                }
                if (root.playing !== "" && asked === root._asked) {
                    if (r.ok.playing)
                        root.at = r.ok.playing
                    else if (began)
                        root.playing = ""
                }
            })
        }
    }
}
