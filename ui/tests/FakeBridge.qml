import QtQuick

// Stands in for Basecamp's `logos`, with a small hub behind it.
QtObject {
    id: bridge

    signal moduleEventReceived(string module, string event, var data)
    signal intentRequested(string requestId, string intent, var params, string requesterName)

    // Every call to the hub, request made of Basecamp and answer given to an intent.
    property var calls: []
    property var requests: []
    property var responses: []
    // With `hold`, calls wait for release().
    property bool hold: false
    property var held: []

    property var adapterList: []
    property var infos: ({})
    property var chatList: []
    // By conversation id, oldest first.
    property var history: ({})
    property var olderAtStart: ({})
    // Method name to an error code that every call to it answers.
    property var failures: ({})
    property var sentRequests: ({})
    property int nextKey: 0

    function onModuleEvent(module, event) { return true }

    function callModuleAsync(module, method, args, done, timeout) {
        calls.push({ method: method, args: args, timeout: timeout })
        var answer = function () {
            var reply = failures[method] ? { error: { code: failures[method], message: "no" } }
                                         : bridge.answer(method, args)
            done(JSON.stringify(JSON.stringify(reply)))
        }
        if (hold)
            held.push(answer)
        else
            answer()
    }

    function release() {
        var now = held
        held = []
        now.forEach(function (f) { f() })
    }

    function request(intent, params, done) {
        requests.push({ intent: intent, params: params, done: done })
    }

    function respond(requestId, ok, data, error) {
        responses.push({ id: requestId, ok: ok, data: data, error: error })
    }

    function called(method) {
        return calls.filter(function (c) { return c.method === method })
    }

    function answer(method, args) {
        var place = method === "window" || method === "act" || method === "members"
                ? JSON.parse(args[0]) : null
        switch (method) {
        case "adapters": return { ok: adapterList }
        case "conversations": return { ok: chatList }
        case "members": return { ok: [] }
        case "inspect_adapter":
            return infos[args[0]] ? { ok: infos[args[0]] } : { error: { code: "unavailable", message: "gone" } }
        case "window": {
            var all = history[place.conversation] || []
            var end = all.length
            if (args[1] !== "") {
                end = all.findIndex(function (m) { return m.key === args[1] })
                if (end < 0)
                    return { error: { code: "not_found", message: "no such message" } }
            }
            var start = Math.max(0, end - Math.min(args[2], 200))
            return { ok: { messages: all.slice(start, end),
                           older: start > 0 ? "more" : olderAtStart[place.conversation] || "start" } }
        }
        case "act": {
            var action = JSON.parse(args[1])
            if (action.type !== "send")
                return { ok: null }
            if (!sentRequests[action.request]) {
                var m = message("s" + (++nextKey), action.text, true)
                sentRequests[action.request] = m.key
                history[place.conversation] = (history[place.conversation] || []).concat([m])
            }
            return { ok: sentRequests[action.request] }
        }
        }
        return { ok: null }
    }

    function message(key, text, me) {
        return { key: key, sender: { address: me ? "@me" : "@them", name: null, me: !!me }, timestamp_ms: 1,
                 body: { type: "text", value: { plain: text, html: null } }, reply_to: null, edited: false,
                 reactions: [], sent: me ? { type: "accepted" } : null, can: [] }
    }

    function adapter(module, state) {
        return { module: module, state: state || "running", accounts: [{ id: "a", address: "@me", name: null,
                 state: { type: "online" } }],
                 info: { contract: "0.1.0", protocol: "P-" + module, settings_app: module + "_ui", address_hint: "@x" } }
    }

    function chat(module, id, unread) {
        return { place: { module: module, account: "a", conversation: id }, protocol: "P-" + module,
                 mark: { pinned: false, muted: false, name: null },
                 conversation: { id: id, name: "Chat " + id, direct: true, state: { type: "joined" },
                                 security: "Sealed with wax", unread: unread || 0, activity_ms: 1, preview: null } }
    }

    function fill(id, count) {
        var list = []
        for (var i = 0; i < count; ++i)
            list.push(message(id + i, "text " + i, false))
        history[id] = list
    }

    function event(name, place) {
        moduleEventReceived("hurdling_cats_module", name, place ? [JSON.stringify(place)] : [])
    }
}
