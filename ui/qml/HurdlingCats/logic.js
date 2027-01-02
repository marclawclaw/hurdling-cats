.pragma library

// The contract this app was written against. While it is 0.x, the first two numbers must match.
var CONTRACT = "0.8"

function compatible(version) {
    var v = String(version)
    var dot = v.lastIndexOf(".")
    return dot > 0 && v.slice(0, dot) === CONTRACT
}

// Text from the network, made safe to show: no control characters and nothing that reorders
// what is around it. It is still only ever shown as plain text.
function clean(text, multiline) {
    var s = String(text === undefined || text === null ? "" : text)
    // The marks for direction belong in long text of some languages, and only confuse in a line of ours.
    if (!multiline)
        s = s.replace(/[\r\n\t\u2028\u2029]+/g, " ").replace(/[\u061c\u200e\u200f]/g, "")
    return s.replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/g, "")
}

// Spaces, and characters that show nothing.
var BLANK = /[\s\u00ad\u115f\u1160\u17b4\u17b5\u180e\u200b-\u200d\u2060-\u2064\u2800\u3164\ufe00-\ufe0f\ufeff\uffa0]/g

// A name as it is shown, "" for one that nobody could see.
function named(text) {
    var s = clean(text).trim()
    return s.replace(BLANK, "") ? s : ""
}

// Like our mark for a person who was verified.
var CHECKS = /(?:[\u2611\u2705\u2713\u2714]|\ud83d[\uddf8\uddf9])\ufe0f?/g

// A name that somebody chose for themselves, who can't give themselves that mark.
function chosen(text) {
    return named(clean(text).replace(CHECKS, ""))
}

var MAX_SHOWN = 20000

function cut(text) {
    var s = clean(text, true)
    return s.length > MAX_SHOWN ? s.slice(0, MAX_SHOWN) + "\n[cut: the message is longer than can be shown]" : s
}

// --- what survives quitting ---

// The hub keeps 1 MiB, and a character takes up to 3 bytes.
var KEEP = Math.floor((1 << 20) / 3)

// Whether what was typed leads to a group, as the adapter's `group_address` tells it.
function leadsToGroup(groupAddress, typed) {
    try {
        return typeof groupAddress === "string" && new RegExp(groupAddress).test(typed.trim())
    } catch (e) {
        // Not a regular expression.
        return false
    }
}

// Drafts, a Map, and messages that aren't sent, as the text that the hub keeps, or "" for none. Messages go first, and what no
// longer fits is left out: then `all` is false. Of a picture or a file only the name is kept, as `lost`.
// Nothing of accounts that are `gone` with Basecamp, which are starts of keys.
function toKeep(drafts, outbox, gone) {
    var goes = function (k) { return !!k && (gone || []).some(function (start) { return k.indexOf(start) === 0 }) }
    var left = KEEP - 100, all = true
    var fits = function (what) {
        var size = JSON.stringify(what).length + 1
        if (size > left)
            return all = false
        left -= size
        return true
    }
    var messages = []
    Object.keys(outbox).forEach(function (k) {
        outbox[k].forEach(function (e) {
            if (e.state === "sent" || goes(k) || goes(e.chat))
                return
            // No note: nobody knows yet whether it went out.
            var kept = { request: e.request, place: e.place, text: e.text, replyTo: e.replyTo, chat: e.chat, parent: e.parent,
                         lost: lost(e), note: e.state === "failed" ? e.note : "" }
            if (fits(kept))
                messages.push(kept)
        })
    })
    var written = {}
    drafts.forEach(function (d, k) {
        var draft = Object.assign({}, d, { attached: undefined, lost: lost(d) })
        if (!goes(k) && !goes(d.chat) && fits([k, draft]))
            written[k] = draft
    })
    var none = !messages.length && !Object.keys(written).length
    return { text: none ? "" : JSON.stringify({ drafts: written, outbox: messages }), all: all }
}

// The name of the picture or file that a draft or a message has, or had before the app closed.
function lost(written) {
    return written.attached ? written.attached.name : written.lost || undefined
}

// What a message that wasn't sent says of its picture or file.
function lostNote(entry) {
    return !entry.lost ? "" : (/[.!?]$/.test(entry.note) ? " " : ". ") + clean(entry.lost) + " wasn't kept" + (entry.text ? ", so sent again, it goes without it." : ".")
}

function fromKept(text) {
    var kept = null
    try {
        kept = JSON.parse(text)
    } catch (e) {
        // Nothing kept yet.
    }
    return { drafts: kept && kept.drafts || {}, outbox: kept && kept.outbox || [] }
}

// What the backend passes on, as the hub's reply: {ok} or {error: {code, message}}.
function reply(payload) {
    var value = null
    try {
        value = JSON.parse(payload)
    } catch (e) {
        return failure("failed", "unreadable reply")
    }
    if (value && typeof value === "object") {
        if (value.error !== undefined && typeof value.error === "object")
            return value
        // The backend's own error: the hub never answered.
        if (value.error !== undefined)
            return failure("unavailable", "no answer from Hurdling Cats")
        if (value.ok !== undefined)
            return value
    }
    return failure("failed", "unreadable reply")
}

function failure(code, message) {
    return { error: { code: code, message: message } }
}

function key(place) {
    return JSON.stringify([place.module, place.account, place.conversation])
}

// --- links into this app ---

// What a link asks for, and its parameter that an adapter's `open_chat` takes.
var LINKS = { "chat.contact.add": "address", "chat.group.join": "invitation" }
var MAX_LINK = 8192

// One that Basecamp opens as this intent. Whoever gets it reads all that is in it.
function link(intent, params) {
    return "basecamp://intent/" + intent + "?p=" + Qt.btoa(JSON.stringify(params)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "")
}

// A link with which others start a chat with this account.
function contactLink(account, protocol) {
    var params = { protocol: protocol, address: account.address }
    if (named(account.name))
        params.name = named(account.name)
    return link("chat.contact.add", params)
}

// An invitation to a group, as a link that opens this app. One that is a link of its own protocol stays as it is.
function groupLink(invitation, group, protocol) {
    if (/^[a-z][a-z0-9+.-]*:/i.test(invitation))
        return invitation
    return link("chat.group.join", { protocol: protocol, invitation: invitation, name: named(group) })
}

// What somebody's link asks for: {intent, to, protocol, name}, or null if that makes no sense. Anybody can have written it.
function asked(intent, params) {
    var p = params || {}, to = LINKS.hasOwnProperty(intent) ? p[LINKS[intent]] : undefined
    if (typeof to !== "string" || typeof p.protocol !== "string" || !to.trim() || to.length > MAX_LINK || clean(to) !== to || !named(p.protocol))
        return null
    return { intent: intent, to: to.trim(), protocol: p.protocol, name: typeof p.name === "string" ? chosen(p.name).slice(0, 60) : "" }
}

// The same for the text of a link, or null if it is none of ours. It may have been copied with line breaks in it.
function readLink(text) {
    var found = /^basecamp:\/\/intent\/([a-z.]+)\?p=([\w-]+)$/i.exec(text.length > MAX_LINK ? "" : text.replace(/\s+/g, ""))
    if (!found)
        return null
    try {
        return asked(found[1].toLowerCase(), JSON.parse(Qt.atob(found[2].replace(/-/g, "+").replace(/_/g, "/"))))
    } catch (e) {
        return null
    }
}

// --- names ---

function short(address) {
    var s = clean(address)
    return s.length <= 32 ? s : s.slice(0, 8) + "…" + s.slice(-6)
}

function nameKey(module, address) {
    return module + "\n" + address
}

// The names the person gave, from the hub's `people`.
function names(people) {
    var out = {}
    people.forEach(function (p) { out[nameKey(p.module, p.address)] = p.name })
    return out
}

// Who was verified, from the hub's `people`, by the same keys. It belongs to an address, never to a name.
function verified(people) {
    var out = {}
    people.forEach(function (p) { if (p.verified) out[nameKey(p.module, p.address)] = true })
    return out
}

// "" for a chat that has no name of any kind.
function called(listed) {
    var c = listed.conversation
    return named(listed.mark && listed.mark.name) || (c.kind === "direct" ? chosen(c.name) : named(c.name))
           || (c.peer ? short(c.peer) : "")
}

function title(listed) {
    var c = listed.conversation
    return called(listed)
           || (c.kind === "direct" ? "Unnamed chat" : c.kind === "group" ? "Unnamed group" : "Unnamed channel")
}

function spaceCalled(listed) {
    return named(listed.mark && listed.mark.name) || named(listed.space.name)
}

function spaceTitle(listed) {
    return spaceCalled(listed) || "Unnamed space"
}

// What to call a sender or member. `address` is what to show beside a name that they chose themselves,
// which proves nothing, and is empty where there is nothing to add.
function person(sender, module, names) {
    if (sender.me)
        return { name: "You", address: "" }
    var given = named(names[nameKey(module, sender.address)])
    var own = chosen(sender.name)
    // That word is ours.
    if (own.replace(BLANK, "").toLowerCase() === "you")
        own = ""
    return { name: given || own || short(sender.address), address: !given && own ? short(sender.address) : "" }
}

// --- faces ---

var TINTS = 8

// Punctuation, accents and symbols, which stand for nobody. QML's regular expressions don't know \p{L}.
var SIGN = /[\u0000-/:-@[-`{-\u00a9\u00ab-\u00b4\u00b6-\u00b9\u00bb-\u00bf\u00d7\u00f7\u02c2-\u036f\u0591-\u05c7\u0600-\u061f\u2000-\u2bff\u2e00-\u2e7f\u2ff0-\u303f\u3099-\u309c\ud800-\uf8ff\ufe00-\ufe6f\uff00-\uff0f\uff1a-\uff20\uff3b-\uff40\uff5b-\uff65\uffe0-\uffff]/

// The first letter or digit of a name, as a capital, or "".
function initial(name) {
    // Array.from would split those of two units.
    var first = [...clean(name).replace(BLANK, "").normalize("NFC")].find(function (c) {
        var n = c.codePointAt(0)
        // Past the first plane are emoji too, and symbols like them.
        return n > 0xffff ? n < 0x1f000 || n >= 0x20000 && n < 0xe0000 : !SIGN.test(c)
    })
    // Some letters have two as their capital.
    return first ? String.fromCodePoint(first.toUpperCase().codePointAt(0)) : ""
}

// What an avatar shows: {letter, tint, shape}. `seed` is who or what it is, never a name that they chose,
// so that nobody gets the look of another by taking their name. `tint` is an index into Tints.
function face(seed, name, shape) {
    var h = 0
    for (var i = 0; i < seed.length; ++i)
        h = (h * 31 + seed.charCodeAt(i)) % 1000003
    return { letter: initial(name), tint: h % TINTS, shape: shape }
}

function personFace(sender, module, names) {
    var f = face(nameKey(module, sender.address), person(sender, module, names).name, "person")
    return sender.me ? Object.assign(f, { tint: -1 }) : f
}

// A direct chat has the look of the person in it.
function chatFace(listed) {
    var c = listed.conversation
    var direct = c.kind === "direct"
    return face(direct && c.peer ? nameKey(listed.place.module, c.peer) : key(listed.place), called(listed), direct ? "person" : "place")
}

function spaceFace(listed) {
    return face(spaceKey(listed), spaceCalled(listed), "place")
}

function accountName(account) {
    return account ? named(account.name) || short(account.address) : ""
}

// The same where several are in sight: two with one name also have their addresses.
function accountCalled(accounts, account) {
    var name = accountName(account)
    var twin = accounts.some(function (a) { return a.id !== account.id && accountName(a) === name })
    return twin ? name + " " + short(account.address) : name
}

// An account to choose from: its name, and whether it is gone when Basecamp closes.
function accountLabel(accounts, account, protocol) {
    return [accountCalled(accounts, account), account.temporary ? "throwaway" : "", clean(protocol)].filter(Boolean).join(" · ")
}

// Each adapter's protocol, by module, as ProtocolBadge shows it. `shown` answers the URL that Basecamp shows a data
// URL at.
function protocols(adapters, shown) {
    var out = {}
    adapters.forEach(function (a) {
        var icon = a.info.icon || ""
        out[a.module] = { name: clean(a.info.protocol), icon: /^[A-Za-z0-9+\/]{1,16384}={0,2}$/.test(icon) ? shown("data:image/png;base64," + icon) : "" }
    })
    return out
}

// The account as rows show it: nothing while its protocol has only one.
function accountTag(adapters, place) {
    var a = adapters.find(function (x) { return x.module === place.module })
    return a && a.accounts.length > 1 ? accountOf(adapters, place) : ""
}

// --- rows of the list ---

function count(n) {
    return n > 99 ? "99+" : String(n)
}

function isEnded(listed) { return listed.conversation.state.type === "ended" }
function isInvited(listed) { return listed.conversation.state.type === "invited" }
function isJoinable(listed) { return listed.conversation.state.type === "joinable" }

// {text, tone: orange, grey, dot, thread or "", bold}
function badge(listed, muted) {
    var c = listed.conversation
    var make = function (text, tone, bold) { return { text: text, tone: tone, bold: bold } }
    if (isInvited(listed))
        return make("", "dot", false)
    if (isJoinable(listed))
        return make("", "", false)
    if (c.kind === "direct" && (c.unread || c.mentions))
        return make(count(c.unread || c.mentions), muted ? "grey" : "orange", !muted)
    if (c.mentions)
        return make("@" + count(c.mentions), "orange", !muted)
    if (c.unread && c.kind === "group")
        return make(count(c.unread), "grey", !muted)
    if (c.marked_unread)
        return make("", "dot", true)
    if (c.unread)
        return make("", "", !muted)
    return c.unread_threads && !muted ? make(count(c.unread_threads), "thread", false) : make("", "", false)
}

// Whether a chat or channel adds to the number on its tab.
function counts(listed, inSpaces) {
    var c = listed.conversation
    if (listed.mark.muted || isJoinable(listed))
        return false
    return c.mentions > 0 || c.marked_unread
           || !inSpaces && (isInvited(listed) || c.unread > 0 && c.kind !== "channel")
}

// --- notifications of the desktop ---

// What the setting offers, from least to most told.
var ALERTS = [
    { is: "off", label: "Off", note: "" },
    { is: "bare", label: "No details", note: "They say that something is new, not who wrote" },
    { is: "name", label: "Who wrote", note: "They name the chat, and never show what was written" },
    { is: "text", label: "Who and what", note: "Whoever sees your screen can read the newest message, perhaps also while it is locked" }
]

// How many new things in a chat the person is told of: none where it is muted, and in a channel only what is for them.
function calling(x, listed) {
    var c = listed.conversation
    var spaces = x.spacesOf[key(listed.place)]
    if (listed.mark.muted || isJoinable(listed) || c.kind === "channel" && spaces && spaces.every(function (s) { return s.mark.muted }))
        return 0
    return isInvited(listed) ? 1 : c.kind === "channel" ? c.mentions : Math.max(c.unread, c.mentions)
}

// {title, text} of the notification for `n` new things.
function alert(listed, n, level) {
    var c = listed.conversation
    var what = isInvited(listed) ? "Invitation"
             : c.kind === "channel" || c.kind === "group" && c.mentions >= n ? plural(n, "mention", "mentions")
             : n === 1 ? "New message" : count(n) + " new messages"
    if (level === "bare")
        return { title: "Hurdling Cats", text: isInvited(listed) ? what : "New message" }
    // The desktop may keep what it showed for longer than a message that disappears.
    var goes = !!c.disappearing && c.disappearing.after_s > 0
    var said = level === "text" && !isInvited(listed) && !goes ? clean(c.preview).slice(0, 300) : ""
    return { title: title(listed).slice(0, 100), text: said || what }
}

// How many chats the number on the icon is about.
function waiting(x) {
    return x.conversations.filter(function (l) {
        return calling(x, l) > 0 || l.conversation.marked_unread && !l.mark.muted
    }).length
}

// An ended chat that another one stands for: a live chat with the same person, or a later ended one.
// Answers a map from the key of each to true.
function replaced(list) {
    var best = {}, out = {}
    var who = function (l) { return JSON.stringify([l.place.module, l.place.account, l.conversation.peer]) }
    var direct = list.filter(function (l) { return l.conversation.kind === "direct" && l.conversation.peer })
    direct.forEach(function (l) {
        var b = best[who(l)]
        if (!b || isEnded(b) && (!isEnded(l) || l.conversation.activity_ms > b.conversation.activity_ms))
            best[who(l)] = l
    })
    direct.forEach(function (l) {
        if (isEnded(l) && best[who(l)] !== l)
            out[key(l.place)] = true
    })
    return out
}

// The newest ended chat with the same person from before this one.
function earlier(listed, list) {
    if (!listed || !listed.conversation.peer)
        return null
    return list.filter(function (l) {
        return l !== listed && isEnded(l) && l.conversation.kind === "direct" && l.conversation.peer === listed.conversation.peer
               && l.place.module === listed.place.module && l.place.account === listed.place.account
               && (!isEnded(listed) || l.conversation.activity_ms < listed.conversation.activity_ms)
    }).sort(newestFirst)[0] || null
}

function newestFirst(a, b) {
    return b.conversation.activity_ms - a.conversation.activity_ms
}

function spaceKey(s) {
    return JSON.stringify([s.module, s.account, s.space.id])
}

function sectionKey(s, section) {
    return JSON.stringify([s.module, s.account, s.space.id, section.name])
}

function inSpace(s, id) {
    return key({ module: s.module, account: s.account, conversation: id })
}

// What the rows are made from, worked out once per change:
// `all` is {adapters, conversations, spaces, names, verified, previews, now}.
function index(all) {
    var x = Object.assign({ byKey: {}, spacesOf: {}, verified: {}, replaced: replaced(all.conversations) }, all)
    all.conversations.forEach(function (l) { x.byKey[key(l.place)] = l })
    all.spaces.forEach(function (s) {
        s.space.sections.forEach(function (section) {
            section.conversations.forEach(function (id) {
                var k = inSpace(s, id)
                x.spacesOf[k] = (x.spacesOf[k] || []).concat([s])
            })
        })
    })
    return x
}

function tabCounts(x) {
    var out = { chats: 0, spaces: 0 }
    x.conversations.forEach(function (l) {
        var spaces = x.spacesOf[key(l.place)]
        if (inChats(x, l) && counts(l, false))
            out.chats++
        if (spaces && counts(l, true) && spaces.some(function (s) { return !s.mark.muted }))
            out.spaces++
    })
    return out
}

function inChats(x, l) {
    return isInvited(l) || !isJoinable(l) && (l.conversation.kind !== "channel" || l.mark.pinned || !x.spacesOf[key(l.place)])
}

// `o` is {selected, drafts, failed}: a key, a Map from keys to what setDraft() was given, and from keys to true.
// `mark` is the state that `line` tells: failed, draft, invited, ended or "".
function chatRow(x, l, o) {
    var c = l.conversation, k = key(l.place)
    var b = badge(l, l.mark.muted)
    var account = accountTag(x.adapters, l.place)
    var preview = x.previews ? clean(c.preview) : ""
    var kept = k !== o.selected && o.drafts.get(k)
    var draft = kept ? clean(kept.text).trim() || (kept.attached || kept.lost ? attachedKind(kept.attached) : "") : ""
    var says = isInvited(l) ? preview || "Invited you" : isEnded(l) ? "Ended" : preview
    var mark = o.failed[k] ? "failed" : draft ? "draft" : isInvited(l) ? "invited" : isEnded(l) ? "ended" : ""
    return {
        type: "chat", key: "chat:" + k, chat: k, title: title(l), extra: "", face: chatFace(l), module: l.place.module,
        verified: c.kind === "direct" && !!c.peer && !!x.verified[nameKey(l.place.module, c.peer)],
        time: c.activity_ms ? time(c.activity_ms, x.now) : "", pinned: l.mark.pinned, muted: l.mark.muted,
        line: mark === "failed" ? "Not sent" : mark === "draft" ? "Draft: " + draft.slice(0, 120)
                                : [account, says.slice(0, 120)].filter(Boolean).join(" · "),
        mark: mark, bold: b.bold, badge: b
    }
}

// Rows of the same title get what tells them apart.
function tellApart(x, rows) {
    // Without the properties of an object, which are names people can choose too.
    var same = Object.create(null)
    rows.forEach(function (r) { if (r.type === "chat") same[r.title] = (same[r.title] || []).concat([r]) })
    Object.keys(same).forEach(function (t) {
        if (same[t].length < 2)
            return
        var of = same[t].map(function (r) { return x.byKey[r.chat] })
        var differ = function (f) { return new Set(of.map(f)).size > 1 }
        var peer = function (l) { return l.conversation.peer ? short(l.conversation.peer) : "" }
        var account = function (l) { return l.place.module + "\n" + l.place.account }
        if (!differ(peer) && !differ(account))
            return
        var extra = same[t].map(function (r, i) {
            var by = differ(peer) ? peer(of[i]) : ""
            return by && by !== r.title ? by : accountOf(x.adapters, of[i].place)
        })
        // The same words after each would tell nothing apart.
        if (new Set(extra).size > 1)
            same[t].forEach(function (r, i) { r.extra = extra[i] })
    })
    return rows
}

function accountOf(adapters, place) {
    var a = adapters.find(function (x) { return x.module === place.module })
    var account = a && a.accounts.find(function (y) { return y.id === place.account })
    return account ? accountCalled(a.accounts, account) : ""
}

function passes(l, filter, selected) {
    var c = l.conversation
    return (!filter.account || filter.account === JSON.stringify([l.place.module, l.place.account]))
           && (!filter.unread || key(l.place) === selected || isInvited(l) || c.marked_unread || c.mentions > 0
               || !l.mark.muted && (c.unread > 0 || c.unread_threads > 0))
}

function chatRows(x, o) {
    var top = [], pinned = [], rest = [], old = []
    x.conversations.forEach(function (l) {
        if (!inChats(x, l) || !passes(l, o.filter, o.selected))
            return
        var c = l.conversation
        var fresh = c.unread > 0 || c.mentions > 0 || c.unread_threads > 0 || c.marked_unread || o.failed[key(l.place)]
        var gone = x.replaced[key(l.place)]
        if (isInvited(l))
            top.push(l)
        else if (isEnded(l) && !fresh && (gone || c.kind !== "direct" && !l.mark.pinned))
            old.push(l)
        else
            (l.mark.pinned ? pinned : rest).push(l)
    })
    var row = function (l) { return chatRow(x, l, o) }
    var rows = tellApart(x, top.sort(newestFirst).concat(pinned.sort(newestFirst), rest.sort(newestFirst)).map(row))
    if (old.length) {
        var open = !!o.expanded["earlier"]
        rows.push({ type: "earlier", key: "earlier", title: "Earlier chats (" + old.length + ")", open: open })
        if (open)
            rows = rows.concat(old.sort(newestFirst).map(row))
    }
    return rows
}

function channelRow(l, space, level, muted, grey) {
    var b = badge(l, muted)
    var k = key(l.place)
    return { type: "channel", key: "channel:" + spaceKey(space) + k, chat: k, title: title(l), level: level,
             icon: { channel: "channel", direct: "person" }[l.conversation.kind] || "group",
             bold: b.bold, badge: b, muted: muted, grey: !!grey }
}

// The channels of closed spaces and sections still show when they are for us, or open.
function calls(l, muted, selected) {
    return l.conversation.mentions > 0 || l.conversation.marked_unread && !muted || key(l.place) === selected
}

// `o` as for chats, and {open, closed, expanded}: maps of open spaces, closed sections, and of spaces
// whose channels to join are shown.
function spaceRows(x, o) {
    var rows = []
    var spaces = x.spaces.filter(function (s) {
        return !o.filter.account || o.filter.account === JSON.stringify([s.module, s.account])
    }).sort(function (a, b) {
        return b.mark.pinned - a.mark.pinned || spaceTitle(a).localeCompare(spaceTitle(b))
    })
    var same = {}
    spaces.forEach(function (s) { var t = s.module + spaceTitle(s); same[t] = (same[t] || 0) + 1 })
    spaces.forEach(function (s) {
        var k = spaceKey(s)
        var open = !!o.open[k]
        var mentions = 0, marked = false, bold = false, any = false
        var inside = [], toJoin = []
        s.space.sections.forEach(function (section) {
            var sk = sectionKey(s, section)
            var sectionOpen = open && (section.name === null || !o.closed[sk])
            var level = section.name === null || !open ? 1 : 2
            var shown = []
            section.conversations.forEach(function (id) {
                var l = x.byKey[inSpace(s, id)]
                if (!l || o.filter.unread && !passes(l, o.filter, o.selected))
                    return
                if (isJoinable(l)) {
                    toJoin.push(l)
                    if (key(l.place) === o.selected && !(open && o.expanded[k]))
                        shown.push(channelRow(l, s, level, false, true))
                    return
                }
                any = true
                var muted = l.mark.muted || s.mark.muted
                var b = badge(l, muted)
                if (!muted) {
                    mentions += l.conversation.mentions
                    marked = marked || l.conversation.marked_unread
                    bold = bold || b.bold
                }
                if (sectionOpen || calls(l, muted, o.selected))
                    shown.push(channelRow(l, s, level, muted))
            })
            if (open && section.name !== null && (shown.length || section.conversations.length && !o.filter.unread))
                inside.push({ type: "section", key: "section:" + sk, id: sk, title: clean(section.name), open: sectionOpen, level: 1 })
            inside = inside.concat(shown)
        })
        if (o.filter.unread && !any)
            return
        rows.push({
            type: "space", key: "space:" + k, id: k, title: spaceTitle(s), face: spaceFace(s), module: s.module, open: open, bold: bold, muted: s.mark.muted,
            pinned: s.mark.pinned,
            extra: same[s.module + spaceTitle(s)] > 1 ? accountOf(x.adapters, { module: s.module, account: s.account })
                                                      : accountTag(x.adapters, s),
            badge: mentions ? { text: "@" + count(mentions), tone: "orange" } : { text: "", tone: marked ? "dot" : "" }
        })
        rows = rows.concat(inside)
        if (open && toJoin.length && !o.filter.unread) {
            rows.push({ type: "more", key: "more:" + k, id: k, title: toJoin.length + " more to join", open: !!o.expanded[k], level: 1 })
            if (o.expanded[k])
                rows = rows.concat(toJoin.map(function (l) { return channelRow(l, s, 2, false, true) }))
        }
    })
    return rows
}

function looksLikeAddress(text) {
    return text.length >= 8 && !/\s/.test(text)
}

// What matches `query` in both tabs, then the messages that `search`, a MessageSearch, has found.
function searchRows(x, o, query, search) {
    var q = query.trim().toLowerCase()
    // 0 for a name that starts with it, 1 for another match, -1 for none.
    var rank = function (names, others) {
        var has = function (how) { return function (s) { return s && how(clean(s).toLowerCase()) } }
        if (names.some(has(function (s) { return s.indexOf(q) === 0 })))
            return 0
        return names.concat(others).some(has(function (s) { return s.indexOf(q) >= 0 })) ? 1 : -1
    }
    var found = { chats: [], channels: [], spaces: [], earlier: [] }
    x.conversations.forEach(function (l) {
        var c = l.conversation
        var spaces = x.spacesOf[key(l.place)] || []
        var r = rank([title(l), c.name], [c.peer, l.protocol].concat(spaces.map(spaceTitle)))
        if (r < 0)
            return
        var row = c.kind === "channel" && spaces.length ? channelRow(l, spaces[0], 0, l.mark.muted, isJoinable(l)) : chatRow(x, l, o)
        if (row.type === "channel")
            row.extra = spaceTitle(spaces[0])
        var into = isEnded(l) ? "earlier" : c.kind === "channel" ? "channels" : "chats"
        found[into].push({ rank: r, row: row })
    })
    x.spaces.forEach(function (s) {
        var r = rank([spaceTitle(s), s.space.name], [s.protocol])
        if (r >= 0)
            found.spaces.push({ rank: r, row: { type: "found", key: "found:" + spaceKey(s), id: spaceKey(s), title: spaceTitle(s), face: spaceFace(s), module: s.module,
                                                extra: accountTag(x.adapters, s) } })
    })
    var rows = []
    ;[["chats", "Chats"], ["channels", "Channels"], ["spaces", "Spaces"], ["earlier", "Earlier chats"]].forEach(function (g) {
        var list = found[g[0]]
        if (!list.length)
            return
        rows.push({ type: "heading", key: "heading:" + g[0], title: g[1] })
        // The hub's order, newest first, within each rank.
        rows = rows.concat(tellApart(x, [0, 1].reduce(function (all, r) {
            return all.concat(list.filter(function (e) { return e.rank === r }).map(function (e) { return e.row }))
        }, [])))
    })
    var start = !rows.length && looksLikeAddress(query.trim())
    var said = search ? messageRows(x, search) : []
    // With nothing found at all, the list says so itself.
    if (rows.length || start || search && (search.found.length || search.phase !== "done"))
        rows = rows.concat(said)
    // Last, so that Enter prefers a message that was found.
    if (start)
        rows.push({ type: "start", key: "start", title: "Start a chat with " + short(query.trim()) + "…", address: query.trim() })
    return rows
}

// --- searching messages ---

// Text as it is compared: small letters without accents.
function fold(text) {
    return text.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "")
}

function words(query) {
    return fold(clean(query)).split(/\s+/).filter(Boolean)
}

// What a message can be found by, "" for nothing.
function searchable(body) {
    return body.type === "text" ? clean(body.value.plain, true).slice(0, MAX_SHOWN)
         : body.type === "media" ? clean([body.value.name, said(body)].filter(Boolean).join(": "), true).slice(0, MAX_SHOWN) : ""
}

// How much of a message a row has room for, and how much of that comes before what was found.
var PIECE = 160
var LEAD = 16

// The part of `text` around the first of `words`, as [{text, hit}] in order.
function piece(text, words) {
    var s = clean(text).replace(/\s+/g, " ").trim()
    // An accent is a letter of its own here or none, so each folded letter needs to know where it came from.
    var folded = "", from = []
    for (var i = 0; i < s.length; ++i) {
        var f = fold(s[i])
        folded += f
        for (var j = 0; j < f.length; ++j)
            from.push(i)
    }
    from.push(s.length)
    var hits = []
    words.forEach(function (w) {
        for (var at = folded.indexOf(w); at >= 0; at = folded.indexOf(w, at + w.length))
            hits.push([from[at], Math.max(from[at] + 1, from[at + w.length])])
    })
    hits.sort(function (a, b) { return a[0] - b[0] })
    var start = 0
    if (hits.length && hits[0][0] > LEAD) {
        start = hits[0][0] - LEAD
        // From the start of a word, if one is near.
        var space = s.indexOf(" ", start)
        if (space >= 0 && space < hits[0][0])
            start = space + 1
    }
    var end = Math.min(s.length, start + PIECE)
    var out = start > 0 ? [{ text: "…", hit: false }] : []
    var put = function (to, hit) {
        var last = out[out.length - 1]
        if (to > start && last && last.hit && hit)
            last.text += s.slice(start, to)
        else if (to > start)
            out.push({ text: s.slice(start, to), hit: hit })
        start = Math.max(start, to)
    }
    hits.forEach(function (h) {
        if (h[0] >= end)
            return
        put(h[0], false)
        put(Math.min(h[1], end), true)
    })
    put(end, false)
    return out
}

// The same for a text that takes markup. Only the bold is ours: whatever the message says stays text.
function marked(pieces) {
    return pieces.map(function (p) {
        var s = p.text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")
        return p.hit ? "<b>" + s + "</b>" : s
    }).join("")
}

// How far the search is, or how far it went. `none` words it for a place where messages would be listed.
function searchNote(s, none) {
    if (s.phase === "searching")
        return "Searching…" + (s.of ? " " + s.searched + " of " + plural(s.of, "chat", "chats") : "")
    if (s.phase !== "done" || !s.of)
        return ""
    var read = s.of - s.failed
    return [read ? (none ? "No match in" : "Searched") + " the newest " + s.depth + " messages of " + plural(read, "chat", "chats")
                   + (s.partly ? ", " + s.partly + " of them only in part" : "") : "",
            s.failed ? plural(s.failed, "chat", "chats") + " couldn't be searched" : ""].filter(Boolean).join(". ")
}

// How many messages of one chat are listed at first.
var FEW = 3

function messageRows(x, s) {
    var note = searchNote(s, !s.found.length)
    if (!note)
        return []
    var found = s.found.filter(function (f) { return x.byKey[f.chat] })
    // Told apart as chats, once each.
    var chats = tellApart(x, found.map(function (f) {
        return { type: "chat", chat: f.chat, title: title(x.byKey[f.chat]), extra: "" }
    }))
    var rows = [{ type: "heading", key: "heading:messages", title: "Messages" }]
    found.forEach(function (f, i) {
        var l = x.byKey[f.chat]
        var row = function (m) {
            m.pieces = m.pieces || piece(m.text, s.words)
            var who = person(m.sender, l.place.module, x.names).name
            return { type: "message", key: "hit:" + f.chat + m.key, of: f.chat, message: m.key, title: chats[i].title, extra: chats[i].extra,
                     face: chatFace(l), module: l.place.module, time: time(m.timestamp_ms, x.now), pinned: false, muted: false, bold: false, badge: { text: "", tone: "" },
                     mark: m.file ? "file" : "", line: who + ": " + m.pieces.map(function (p) { return p.text }).join(""),
                     pieces: [{ text: who + ": ", hit: false }].concat(m.pieces) }
        }
        rows = rows.concat(f.messages.slice(0, FEW).map(row))
        var more = f.messages.slice(FEW)
        if (!more.length)
            return
        rows.push({ type: "moreFound", key: "moreFound:" + f.chat, id: f.chat, title: more.length + " more in " + chats[i].title,
                    open: !!s.open[f.chat] })
        if (s.open[f.chat])
            rows = rows.concat(more.map(row))
    })
    rows.push({ type: "note", key: "note:messages", title: note })
    return rows
}

// --- messages ---

function sameDay(a, b) {
    return new Date(a).toDateString() === new Date(b).toDateString()
}

function time(ms, now) {
    var then = new Date(ms)
    if (sameDay(ms, now))
        return clock(ms)
    if (now - ms < 6 * 86400000 && ms < now)
        return Qt.formatDateTime(then, "ddd")
    return Qt.formatDateTime(then, then.getFullYear() === new Date(now).getFullYear() ? "d MMM" : "d MMM yyyy")
}

function clock(ms) {
    return Qt.formatDateTime(new Date(ms), "hh:mm")
}

function fullTime(ms) {
    return Qt.formatDateTime(new Date(ms), "ddd d MMMM yyyy, hh:mm:ss")
}

function day(ms, now) {
    if (sameDay(ms, now))
        return "Today"
    if (sameDay(ms + 86400000, now))
        return "Yesterday"
    var then = new Date(ms)
    return Qt.formatDateTime(then, then.getFullYear() === new Date(now).getFullYear() ? "ddd d MMMM" : "ddd d MMMM yyyy")
}

// The key of the first message from others after `readTo`, or of the first at all without it.
function firstNew(messages, readTo) {
    var at = messages.findIndex(function (m) { return m.key === readTo })
    var first = messages.slice(at + 1).find(function (m) { return !m.sender.me })
    return first ? first.key : ""
}

var GROUP_MS = 5 * 60000

// Messages, oldest first, as the rows that show them. A row is {type, key, last, day, isNew} and
// `last` is the key of its newest message:
// - "message": {message, first, newestMine}. `first` starts a group, and shows who and when.
// - "events" or "locked": {messages}, two or more in a row
// `o` is {now, newFrom}.
function arrange(messages, o) {
    var rows = []
    var mine = ""
    messages.forEach(function (m) { if (m.sender.me && m.body.type !== "notice") mine = m.key })
    var foldOf = function (m) { return m.body.type === "notice" ? "events" : m.body.type === "locked" ? "locked" : "" }
    var before = null
    messages.forEach(function (m, i) {
        var newDay = !before || !sameDay(before.timestamp_ms, m.timestamp_ms)
        var isNew = m.key === o.newFrom
        var fold = foldOf(m)
        var last = rows[rows.length - 1]
        if (fold && last && last.type === fold && !newDay && !isNew) {
            last.messages.push(m)
            last.last = m.key
        } else {
            var next = messages[i + 1]
            var start = { key: m.key, last: m.key, day: newDay ? day(m.timestamp_ms, o.now) : "", isNew: isNew }
            if (fold && next && foldOf(next) === fold && sameDay(m.timestamp_ms, next.timestamp_ms) && next.key !== o.newFrom) {
                rows.push(Object.assign(start, { type: fold, key: "fold:" + m.key, messages: [m] }))
            } else {
                var first = newDay || isNew || m.body.type === "notice" || !last || last.type !== "message"
                        || before.body.type === "notice" || before.sender.address !== m.sender.address
                        || before.sender.me !== m.sender.me || m.timestamp_ms - before.timestamp_ms > GROUP_MS
                rows.push(Object.assign(start, { type: "message", message: m, first: first, newestMine: m.key === mine }))
            }
        }
        before = m
    })
    return rows
}

// What to say of how far a message of ours went: {text, icon, error, info, retry}. Most need nothing said.
// `icon`, here and below, is a name in Icons. Two checks are only for a message that is known to have arrived.
function sentLabel(sent, newest) {
    var say = function (text, icon, more) { return Object.assign({ text: text, icon: icon, error: false, info: false, retry: false }, more) }
    switch (sent ? sent.type : "") {
    case "": return say("", "")
    case "queued": return say("Sending…", "clock")
    case "failed": return say("Not sent", "warning", { error: true, retry: !!(sent.value && sent.value.retry) })
    case "handed_off": return newest ? say("Sent, arrival not confirmed", "check", { info: true }) : say("", "")
    case "accepted": return newest ? say("Sent", "check") : say("", "")
    case "delivered": return newest ? say("Delivered", "checks") : say("", "")
    }
    return say("Unknown send state", "info")
}

// What a body says when it is not text.
function bodyNote(body) {
    switch (body.type) {
    case "text": return ""
    case "media": {
        var name = clean(body.value.name) || "no name"
        // One that is too large, or still on its way.
        return body.value.image ? "Picture" : isVoice(body) ? "Voice message" : hasFile(body) ? "File: " + name
             : body.value.kind === "image" ? "Picture not shown: " + name
             : ["file", "audio"].indexOf(body.value.kind) >= 0 ? "File not shown: " + name
                                           : "Attachment: " + name + " (" + clean(body.value.kind) + ")\nIt can't be opened here."
    }
    case "notice": return clean(body.value)
    case "deleted": return "Message deleted"
    case "locked": return "Encrypted. This device can't read it."
    case "unsupported": return "Can't be shown here: " + clean(body.value)
    }
    return "A kind of message this version doesn't know"
}

function bodyIcon(body) {
    return { media: "clip", deleted: "trash", locked: "lock" }[body.type] || "info"
}

// What the sender wrote, with a picture or alone.
function said(body) {
    return body.type === "text" ? body.value.plain : body.type === "media" && body.value.caption || ""
}

function hasPicture(body) {
    return body.type === "media" && !!body.value.image
}

function hasFile(body) {
    return body.type === "media" && !!body.value.file
}

function isVoice(body) {
    return hasFile(body) && typeof body.value.file.duration_ms === "number"
}

// What the hub made of a picked file or a recording. Only pictures have a size in pixels.
function isPicture(attached) {
    return !!attached && attached.width !== undefined
}

function attachedKind(attached) {
    return !attached ? "Attachment" : isPicture(attached) ? "Picture" : attached.duration_ms !== null ? "Voice message" : "File"
}

// Whether the hub can make a picture of the file with this name.
function namesPicture(name) {
    return /\.(jpe?g|png|gif|webp)$/i.test(name)
}

// Of a file in base64.
function bytesOf(data) {
    return data.length / 4 * 3 - (data.match(/=*$/)[0].length)
}

function fileSize(bytes) {
    return bytes < 1024 ? plural(bytes, "byte", "bytes") : bytes < 1048576 ? Math.ceil(bytes / 1024) + " KB" : (bytes / 1048576).toFixed(1) + " MB"
}

// Of a recording: "0:07".
function length(ms) {
    var s = Math.round(ms / 1000)
    return Math.floor(s / 60) + ":" + String(s % 60).padStart(2, "0")
}

function preview(body) {
    var text = body.type === "text" ? body.value.plain : [bodyNote(body), said(body)].filter(Boolean).join(": ")
    return clean(text).slice(0, 120)
}

// A message's picture, as Pictures takes it. An edit may bring another one.
function pictureOf(place, message) {
    var v = message.body.value
    return { id: JSON.stringify([key(place), message.key, v.name, v.image.width, v.image.height]), place: place, key: message.key }
}

// The size to show a picture at: as large as it is, if there is room. One whose size isn't known gets some.
function fit(size, room) {
    var known = size.width > 0 && size.height > 0
    var w = known ? size.width : 240, h = known ? size.height : 160
    var scale = Math.min(1, room.width / w, room.height / h)
    return Qt.size(Math.max(24, Math.round(w * scale)), Math.max(24, Math.round(h * scale)))
}

// The path in the URL of a file that the person picked.
function path(url) {
    return decodeURIComponent(String(url).replace(/^file:\/\//, ""))
}

function plural(n, one, many) {
    return n + " " + (n === 1 ? one : many)
}

// How long something takes, in the largest unit that fits.
function span(seconds) {
    var units = [[604800, "week"], [86400, "day"], [3600, "hour"], [60, "minute"], [1, "second"]]
    var unit = units.filter(function (u) { return seconds % u[0] === 0 })[0]
    return plural(seconds / unit[0], unit[1], unit[1] + "s")
}

// What may be chosen for how long messages stay, and what was chosen elsewhere.
function spans(now) {
    var all = [0, 30, 300, 3600, 28800, 86400, 604800, 2419200]
    if (now && all.indexOf(now) < 0)
        all = all.concat([now]).sort(function (a, b) { return a - b })
    return all
}

// When a message disappears, for Message info.
function vanishing(message) {
    if (!message || !message.disappears)
        return ""
    return message.disappears.at_ms ? "Disappears " + fullTime(message.disappears.at_ms)
                                    : "Disappears " + span(message.disappears.after_s) + " after you read it"
}

function threadLine(thread, now) {
    return plural(thread.count, "reply", "replies") + " · " + (sameDay(thread.activity_ms, now) ? clock(thread.activity_ms)
                                                                                                : time(thread.activity_ms, now))
}

// --- groups ---

// Whether the adapter offers `what` for a chat, a member or a message.
function can(thing, what) {
    return (thing.can || []).indexOf(what) >= 0
}

// Whether a chat stays, ended, once it is left.
function keptWhenLeft(listed) {
    return listed.conversation.leaving === "kept" && ["invited", "joinable", "ended"].indexOf(listed.conversation.state.type) < 0
}

function canLeave(listed) {
    return listed.conversation.leaving !== "none" || isEnded(listed)
}

function leaveLabel(listed) {
    return isEnded(listed) ? "Delete chat…" : listed.conversation.kind === "group" ? "Leave group…" : "Leave…"
}

// What leaving does, which differs by protocol.
function leaveNote(listed) {
    switch (listed.conversation.leaving) {
    case "kept": return "You get nothing new from it, and need an invitation to come back. What was said stays here to read, "
                        + "until you delete it."
    case "forgotten": return "Its messages are removed from this computer. Nobody else is told."
    }
    return "You may need an invitation to come back."
}

// Whether we are the only admin among people of whom we could make another one.
function onlyAdmin(members) {
    return members.some(function (m) { return m.me && m.role === "admin" })
           && !members.some(function (m) { return !m.me && m.role === "admin" })
           && members.some(function (m) { return !m.me && can(m, "set_role") })
}

// --- accounts ---

// Every account and adapter that is not working, as {text, module, fix: "settings", "reconnect" or ""}.
function troubles(adapters) {
    return adapters.reduce(function (all, a) {
        var name = clean(a.info.protocol)
        var say = function (text, fix) { return { text: text, module: a.module, fix: fix } }
        if (a.state === "not_running")
            return all.concat([say(name + " isn't running", "reconnect")])
        if (a.state !== "running")
            return all.concat([say(name + " needs an update", "")])
        return all.concat(a.accounts.filter(function (x) { return x.state.type !== "online" }).map(function (x) {
            var who = a.accounts.length > 1 ? name + " (" + accountCalled(a.accounts, x) + ")" : name
            return say(x.state.type === "connecting" ? who + ": connecting…"
                       : x.state.type === "offline" ? who + ": offline" : who + " needs attention", "settings")
        }))
    }, [])
}

// Basecamp hides a tab by moving it out of the window, up and to the left, and it stays `visible`.
// `at` is the view's position on the screen.
function onScreen(at, window, view) {
    return !(at.x + view.width <= window.x && at.y + view.height <= window.y)
}

// Makes a ListModel of {key, json} rows match `items`, touching only what differs, so that a
// view keeps its delegates and its place.
function sync(model, items, keyOf) {
    var wanted = new Set(items.map(keyOf))
    // The model's rows as they are now, because asking the model is slow.
    var have = []
    for (var j = 0; j < model.count; ++j) {
        var row = model.get(j)
        have.push({ key: row.key, json: row.json })
    }
    for (var end = have.length; end > 0;) {
        // Gone rows are removed a run at a time.
        var from = end
        while (from > 0 && !wanted.has(have[from - 1].key))
            --from
        if (from < end) {
            model.remove(from, end - from)
            have.splice(from, end - from)
        }
        end = from - 1
    }
    var there = new Set(have.map(function (r) { return r.key }))
    for (var i = 0; i < items.length; ++i) {
        var next = { key: keyOf(items[i]), json: JSON.stringify(items[i]) }
        if (i < have.length && have[i].key === next.key) {
            if (have[i].json !== next.json)
                model.setProperty(i, "json", next.json)
        } else if (!there.has(next.key)) {
            model.insert(i, next)
            have.splice(i, 0, next)
            continue
        } else {
            var at = i + 1
            while (have[at].key !== next.key)
                ++at
            model.move(at, i, 1)
            have.splice(i, 0, have.splice(at, 1)[0])
            if (have[i].json !== next.json)
                model.setProperty(i, "json", next.json)
        }
        have[i] = next
    }
}
