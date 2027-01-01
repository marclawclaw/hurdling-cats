import QtQuick

// Stands in for Basecamp's `logos`, with a small hub behind it.
QtObject {
    id: bridge

    signal intentRequested(string requestId, string intent, var params, string requesterName)

    signal viewModuleReadyChanged(string module, bool ready)

    property bool backendReady: true
    readonly property QtObject backend: QtObject {
        property string link: ""
        signal answered(int id, string reply)
        signal happened(string event, string place)
        function linkTaken() { link = "" }
        function ask(id, method, args, timeout) {
            bridge.ask(method, JSON.parse(args), function (reply) { answered(id, reply) }, timeout)
        }
    }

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
    property var spaceList: []
    property var peopleList: []
    property var memberList: []
    // By conversation id.
    property var threadLists: ({})
    property var readTo: ({})
    property string uiState: ""
    property string kept: ""
    property string keyIn: "keyring"
    // As `hold`, for what is kept alone.
    property bool holdKept: false
    // By conversation id, oldest first.
    property var history: ({})
    property var olderAtStart: ({})
    // Method name to an error code that every call to it answers.
    property var failures: ({})
    // The same for single calls: an error code or "", by method and arguments.
    property var failing: null
    property var sentRequests: ({})
    // Does what it is asked with `act`, and nobody hears of it.
    property bool losesAnswers: false
    // How often each adapter stopped.
    property var stops: ({})
    property int nextKey: 0
    // A cat's head, 48 by 32, in base64.
    readonly property string cat: "iVBORw0KGgoAAAANSUhEUgAAADAAAAAgCAIAAADbtmxLAAAAnElEQVR42u3YMQqAMAwF0ByngyfS83hLj+Hk5FDooFDSn3xNIZBN"
            + "8/soklLl3LdQJQnyA5WywMvoe0WfWAvT6HvnBLVEwDTaOyHokThkAnoFSGy5lqf+IEuBIJKmbxL483TcFdMcYpvkMw1xDv0Meode"
            + "x1qrs3DnnQRRQbEGI8lEOVwTlINx8rMs4mlvNHFvriSKw1Xa0ZE/G9R1A+LXKqnwaWYkAAAAAElFTkSuQmCC"
    property string invitation: "https://p.example/#"
    // What `open_image` answers.
    property var picked: ({ name: "cat.png", mime: "image/png", width: 48, height: 32, data: cat })

    // What `open_file` and `recorded` answer, and what `sound` says of the microphone and the speakers.
    property var pickedFile: ({ name: "trip.pdf", mime: "application/pdf", duration_ms: null, data: "QUJDRA==" })
    property var said: ({ name: "Voice message.ogg", mime: "audio/ogg", duration_ms: 7200, data: "T2dnUw==" })
    property var recording: null
    property var playing: null

    function isViewModuleReady(module) { return backendReady }
    function module(name) { return name === "hurdling_cats_ui" ? backend : null }

    function ask(method, args, done, timeout) {
        calls.push({ method: method, args: args, timeout: timeout })
        var answer = function () {
            var code = failures[method] || failing && failing(method, args)
            var reply = code ? { error: { code: code, message: "no" } } : bridge.answer(method, args)
            if (method === "act" && losesAnswers)
                reply = { error: { code: "unavailable", message: "no answer" } }
            done(JSON.stringify(reply))
        }
        if (method === "kept" || method === "set_kept" ? holdKept : hold)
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
        var place = ["window", "act", "members", "threads", "image"].indexOf(method) >= 0 ? JSON.parse(args[0]) : null
        switch (method) {
        case "adapters": return { ok: adapterList }
        case "conversations": return { ok: chatList }
        case "spaces": return { ok: spaceList }
        case "people": return { ok: peopleList }
        case "members": return { ok: memberList }
        case "threads": return { ok: threadLists[place.conversation] || [] }
        case "verify_person": {
            // Like the hub: kept by module and address, and nobody is kept for nothing.
            var at = function (p) { return p.module === args[0] && p.address === args[1] }
            var person = peopleList.find(at) || { module: args[0], address: args[1], name: "" }
            peopleList = peopleList.filter(function (p) { return !at(p) })
                                   .concat([Object.assign({}, person, { verified: args[2] })])
                                   .filter(function (p) { return p.name || p.verified })
            return { ok: null }
        }
        case "ui_state": return { ok: uiState }
        case "set_ui_state":
            uiState = args[0]
            return { ok: null }
        case "kept": return { ok: { text: kept, key_in: keyIn } }
        case "set_kept":
            kept = args[0]
            return { ok: null }
        case "open_chat": return { ok: { module: args[0], account: args[1], conversation: "with " + args[2] } }
        case "create_group": return { ok: { module: args[0], account: args[1], conversation: "group " + args[2] } }
        case "invite_link": return { ok: { link: invitation + (++nextKey) + "x".repeat(480), note: "Lets one person in" } }
        case "inspect_adapter":
            return infos[args[0]] ? { ok: infos[args[0]] } : { error: { code: "unavailable", message: "gone" } }
        case "manage": {
            var managed = JSON.parse(args[0]), change = JSON.parse(args[1])
            var about = function (m) { return m.address === change.address }
            edit(managed, function (c) {
                if (change.type === "rename")
                    c.name = change.name
                else if (change.type === "set_inviters")
                    c.inviters = change.who
                else if (change.type === "set_disappearing")
                    c.disappearing = { after_s: change.after_s, can_set: true }
            })
            if (change.type === "remove")
                memberList = memberList.filter(function (m) { return !about(m) })
            else if (change.type === "set_role")
                memberList = memberList.map(function (m) { return about(m) ? Object.assign({}, m, { role: change.role }) : m })
            return { ok: null }
        }
        case "leave":
            edit(JSON.parse(args[0]), function (c) {
                if (c.leaving === "kept")
                    c.state = { type: "ended", value: "You left this group." }
            })
            return { ok: null }
        case "window": {
            var all = history[place.conversation] || []
            var end = all.length
            if (args[1] !== "") {
                end = all.findIndex(function (m) { return m.key === args[1] })
                if (end < 0)
                    return { error: { code: "not_found", message: "no such message" } }
            }
            var start = Math.max(0, end - Math.min(args[2], 200))
            var shown = all.slice(start, end)
            var read = readTo[place.conversation]
            return { ok: { messages: shown, older: start > 0 ? "more" : olderAtStart[place.conversation] || "start",
                           read_to: shown.some(function (m) { return m.key === read }) ? read : null } }
        }
        case "image": return { ok: "data:image/png;base64," + cat }
        case "open_image": return { ok: picked }
        case "save_file": return { ok: args[3].split("/").pop() }
        case "open_file": return { ok: pickedFile }
        case "record":
            recording = { ms: 0, most_ms: 52000, level: 0, full: false }
            return { ok: null }
        case "recorded":
            recording = null
            return { ok: said }
        case "discard_recording":
            recording = null
            return { ok: null }
        case "play":
        case "play_file":
            playing = { ms: 0, of_ms: 7200 }
            return { ok: null }
        case "stop_playing":
            playing = null
            return { ok: null }
        case "sound": return { ok: { recording: recording, playing: playing } }
        case "act": {
            var action = JSON.parse(args[1])
            if (action.type === "thread")
                return { ok: place.conversation + "/" + action.key }
            if (action.type !== "send" && action.type !== "send_file")
                return { ok: null }
            if (action.run !== (adapterList.find(function (a) { return a.module === place.module }).accounts[0] || {}).run)
                return { error: { code: "unavailable", message: "restarted" } }
            if (!sentRequests[action.request]) {
                var m = message("s" + (++nextKey), action.text, true)
                if (action.image)
                    m.body = picture(action.image.name, 48, 32, action.text || null).body
                if (action.file)
                    m.body = file(m.key, action.file.name, 4, action.file.duration_ms, action.text || null).body
                sentRequests[action.request] = m.key
                history[place.conversation] = (history[place.conversation] || []).concat([m])
            }
            return { ok: sentRequests[action.request] }
        }
        }
        return { ok: null }
    }

    // Gives the list a changed copy of a chat.
    function edit(place, how) {
        chatList = chatList.map(function (l) {
            if (l.place.conversation !== place.conversation)
                return l
            var c = Object.assign({}, l.conversation)
            how(c)
            return Object.assign({}, l, { conversation: c })
        })
    }

    function message(key, text, me) {
        return { key: key, sender: { address: me ? "@me" : "@them", name: null, me: !!me }, timestamp_ms: 1,
                 body: { type: "text", value: { plain: text, html: null } }, reply_to: null, edited: false,
                 reactions: [], sent: me ? { type: "accepted" } : null, thread: null, can: [] }
    }

    function picture(key, width, height, caption) {
        return Object.assign(message(key, "", false), { body: { type: "media", value: { kind: "image", name: key + ".png",
                             caption: caption || null, image: { width: width, height: height } } } })
    }

    // A voice message if it has a duration.
    function file(key, name, bytes, duration, caption) {
        return Object.assign(message(key, "", false), { body: { type: "media", value: { kind: duration ? "audio" : "file",
                             name: name, caption: caption || null, image: null,
                             file: { bytes: bytes, duration_ms: duration || null } } } })
    }

    // One that is said to have stopped, or is restarted, is another run from then on, which has forgotten all requests.
    function restartAdapter(module) {
        stops[module] = (stops[module] || 0) + 1
        sentRequests = {}
    }

    function adapter(module, state) {
        if (state && state !== "running")
            restartAdapter(module)
        return { module: module, state: state || "running", accounts: [{ id: "a", address: "@me", name: null,
                 state: { type: "online" }, new_groups: "none", run: !state || state === "running" ? module + " " + (stops[module] || 0) : "", sends_images: true, max_file: 40960 }],
                 info: { contract: "0.8.0", protocol: "P-" + module, settings_app: module + "_ui", address_hint: "@x" } }
    }

    function chat(module, id, unread) {
        return { place: { module: module, account: "a", conversation: id }, protocol: "P-" + module,
                 mark: { pinned: false, muted: false, name: null },
                 conversation: { id: id, name: "Chat " + id, kind: "direct", peer: null, state: { type: "joined" },
                                 security: "Sealed with wax", unread: unread || 0, mentions: unread || 0, unread_threads: 0,
                                 marked_unread: false, activity_ms: 1, preview: null, invites: "none" } }
    }

    // One that we run, and that stays to be read once we left.
    function group(module, id) {
        var listed = chat(module, id, 0)
        Object.assign(listed.conversation, { kind: "group", leaving: "kept", can: ["rename", "set_inviters"], inviters: "everyone" })
        return listed
    }

    function member(address, role, can) {
        return { address: address, name: null, me: address === "@me", role: role || "member", can: can || [] }
    }

    // `sections` is {name: [ids]}, "" being the channels of no section.
    function space(module, id, sections) {
        return { module: module, account: "a", protocol: "P-" + module, mark: { pinned: false, muted: false, name: null },
                 space: { id: id, name: "Space " + id, sections: Object.keys(sections).map(function (n) {
                     return { name: n || null, conversations: sections[n] }
                 }) } }
    }

    function fill(id, count) {
        var list = []
        for (var i = 0; i < count; ++i)
            list.push(message(id + i, "text " + i, false))
        history[id] = list
    }

    function event(name, place) {
        backend.happened(name, place ? JSON.stringify(place) : "")
    }
}
