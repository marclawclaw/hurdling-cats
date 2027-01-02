import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

// Our name in Ratspeak, and the ways to reach others. The adapter asks the node and holds the state; this shows
// `settings` as it is, and reads it again whenever told.
Rectangle {
    id: root

    readonly property string adapter: "hurdling_cats_ratspeak_module"
    // Basecamp's `logos`; tests put their own here.
    property var bridge: logos

    // The adapter's answer to `settings`, or null before the first.
    property var settings: null
    // Why the last thing asked was refused.
    property string refused: ""
    property bool unreachable: false
    // How connecting to Hurdling Cats went.
    property string connected: ""
    // The chat.account.add request waiting for the person, or "", and who asks.
    property string adding: ""
    property string asker: ""

    // Whether there is a name and the node runs. Only then can connections be changed.
    readonly property bool open: settings !== null && settings.open
    readonly property string condition: settings === null ? "" : settings.state.type
    // Whether there is no way to anybody yet: no server, and no local network.
    readonly property bool alone: open && condition === "attention"
    // The server whose limits are shown before connecting to it, or null.
    property var limited: null
    // Whether the person asked for more servers than the first.
    property bool more: false
    readonly property bool choosing: open && (more || settings.connections.length === 0)
    onChoosingChanged: limited = null
    // It shows at the top, and what was clicked may be far below.
    onRefusedChanged: if (refused !== "") scroll.contentItem.contentY = 0
    readonly property bool named: settings !== null && settings.name !== ""

    // Text from the network: shown plain, on one line, and unable to reorder what is around it.
    function clean(text) {
        return String(text || "").replace(/[\u0000-\u001f\u007f-\u009f\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]/g, " ")
    }

    function ask(method, args, done) {
        bridge.callModuleAsync(adapter, method, args, function (payload) {
            var reply = {}
            try {
                reply = JSON.parse(payload)
                // Adapters answer in a string, which the bridge quotes once more.
                if (typeof reply === "string")
                    reply = JSON.parse(reply)
            } catch (e) {}
            // The bridge's own errors are plain text: the adapter didn't answer.
            unreachable = reply.ok === undefined && !(reply.error && reply.error.message)
            if (reply.ok !== undefined)
                done(reply.ok)
            else
                refused = unreachable ? "" : clean(reply.error.message)
        }, 20000)
    }

    function refresh() {
        ask("settings", [], function (s) {
            settings = s
        })
    }

    // `after` runs only if it worked.
    function act(method, args, after) {
        refused = ""
        ask(method, args, function () {
            if (after)
                after()
            refresh()
        })
    }

    function choose(server) {
        if (server.limits !== "" && limited !== server)
            return limited = server
        act("join_server", [server.id, server.limits !== ""], () => { limited = null; more = false })
    }

    // What the adapter says counts, not what was clicked.
    function discover(how) {
        act("discover", [how])
    }

    function register() {
        connected = "Waiting for Hurdling Cats…"
        bridge.request("chat.adapter.register", { module: adapter }, function (res) {
            connected = res.ok ? "Connected to Hurdling Cats."
                      : res.error === "cancelled" ? "Not connected: you cancelled."
                      : res.error === "unavailable" ? "Hurdling Cats is not installed."
                      : "Hurdling Cats did not connect it (" + clean(res.error) + ")."
        })
    }

    function answer(yes) {
        var request = adding
        adding = ""
        bridge.respond(request, yes, yes ? { module: adapter } : null, yes ? "" : "cancelled")
    }

    color: Theme.palette.background

    Component.onCompleted: {
        bridge.onModuleEvent(adapter, "settings_changed")
        refresh()
    }

    // Events sent while the adapter starts are lost.
    Timer {
        interval: root.settings !== null ? 30000 : 3000
        repeat: true
        running: true
        onTriggered: root.refresh()
    }

    Connections {
        target: root.bridge

        function onModuleEventReceived(module, event, data) {
            if (module === root.adapter)
                root.refresh()
        }

        function onIntentRequested(requestId, intent, params, requesterName) {
            if (intent !== "chat.account.add")
                return
            if (root.adding !== "")
                root.answer(false)
            root.asker = requesterName ? root.clean(requesterName) : "Another app"
            root.adding = requestId
        }
    }

    component Heading: LogosText {
        Layout.topMargin: Theme.spacing.medium
        font.weight: Theme.typography.weightBold
    }
    component Note: LogosText {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        color: Theme.palette.textSecondary
    }

    // Servers to choose from, or that were found, each with a button.
    component Servers: ColumnLayout {
        id: servers
        required property string name
        property alias title: title.text
        property alias model: rows.model
        property var about: server => ""
        signal chosen(var server)
        visible: rows.count > 0
        Layout.fillWidth: true
        spacing: Theme.spacing.small
        LogosText {
            id: title
            visible: text !== ""
            color: Theme.palette.textSecondary
            font.pixelSize: Theme.typography.secondaryText
            font.weight: Theme.typography.weightBold
        }
        Repeater {
            id: rows
            RowLayout {
                id: row
                required property var modelData
                required property int index
                Layout.fillWidth: true
                spacing: Theme.spacing.medium
                LogosText {
                    objectName: servers.name + row.index
                    Layout.maximumWidth: root.width / 3
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: root.clean(row.modelData.name)
                }
                LogosText {
                    objectName: servers.name + "About" + row.index
                    Layout.fillWidth: true
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    color: Theme.palette.textSecondary
                    text: root.clean(servers.about(row.modelData))
                }
                LogosButton {
                    objectName: servers.name + "Connect" + row.index
                    visible: !row.modelData.joined
                    compact: true
                    text: "Connect"
                    Accessible.name: "Connect to " + root.clean(row.modelData.name)
                    onClicked: servers.chosen(row.modelData)
                }
            }
        }
    }

    LogosScrollView {
        id: scroll
        anchors.fill: parent

        ColumnLayout {
            width: root.width
            spacing: Theme.spacing.large

            LogosPageHeader {
                Layout.fillWidth: true
                Layout.topMargin: Theme.pageMargin(root.width)
                Layout.leftMargin: Theme.pageMargin(root.width)
                Layout.rightMargin: Theme.pageMargin(root.width)
                title: "Ratspeak"
                subtitle: "Ratspeak chats in Hurdling Cats"
            }

            ColumnLayout {
                Layout.fillWidth: true
                Layout.leftMargin: Theme.pageMargin(root.width)
                Layout.rightMargin: Theme.pageMargin(root.width)
                Layout.bottomMargin: Theme.pageMargin(root.width)
                spacing: Theme.spacing.medium

                LogosNotice {
                    objectName: "adding"
                    Layout.fillWidth: true
                    shown: root.adding !== ""
                    title: root.asker + " asks to show your Ratspeak chats"
                    message: "They are your private chats with people on Ratspeak, and on other apps for LXMF messages."
                             + (root.alone ? "\n\nNobody can be reached yet. Connect to a server below first." : "")
                    actions: [
                        LogosButton {
                            objectName: "allow"
                            enabled: root.settings !== null
                            text: "Show them"
                            variant: LogosButton.Variant.Primary
                            onClicked: root.answer(true)
                        },
                        LogosButton {
                            objectName: "refuse"
                            text: "Cancel"
                            onClicked: root.answer(false)
                        }
                    ]
                }
                LogosNotice {
                    objectName: "error"
                    Layout.fillWidth: true
                    severity: LogosNotice.Error
                    message: root.unreachable ? "The Ratspeak adapter is not answering." : root.refused
                    shown: message !== ""
                }
                LogosNotice {
                    objectName: "trouble"
                    Layout.fillWidth: true
                    severity: LogosNotice.Warning
                    shown: root.condition === "offline"
                    title: "Not connected"
                    message: shown ? root.clean(root.settings.state.value) + "\n\nHurdling Cats keeps trying." : ""
                }

                Note {
                    visible: root.settings === null
                    text: "Starting…"
                }

                LogosFormLayout {
                    objectName: "account"
                    visible: root.settings !== null
                    Layout.fillWidth: true
                    rightActions: [
                        LogosButton {
                            objectName: "save"
                            text: "Save"
                            enabled: nickname.changed
                            onClicked: root.act("set_name", [nickname.text.trim()])
                        }
                    ]

                    LogosFormField {
                        label: "State"
                        LogosText {
                            objectName: "state"
                            text: ({ "": "", online: "Connected", connecting: "Connecting…", offline: "No connection" })[root.condition]
                                  ?? (root.named ? "Connect to a server below" : "Choose your name to start")
                        }
                    }
                    LogosFormField {
                        label: "Your name"
                        help: "Everyone on the networks you connect to can see it."
                        LogosTextField {
                            id: nickname
                            objectName: "nickname"
                            readonly property string known: root.settings !== null ? root.clean(root.settings.name) : ""
                            readonly property bool changed: text.trim() !== "" && text.trim() !== known
                            // News must not take away what is being typed.
                            onKnownChanged: text = known
                        }
                    }
                    LogosFormField {
                        visible: root.settings !== null && root.settings.address !== ""
                        label: "Your address"
                        help: "Give it to people who should be able to write to you, in Ratspeak or another app for LXMF such as Sideband."
                        LogosCopyableText {
                            objectName: "address"
                            text: root.settings !== null ? root.clean(root.settings.address) : ""
                        }
                    }
                }

                Heading {
                    visible: root.open
                    text: "Connections"
                }
                Note {
                    visible: root.open
                    text: "To reach people outside your local network, connect to at least one server. You and the other person don't "
                          + "need the same one, as long as the servers are connected to each other."
                }
                Repeater {
                    model: root.open ? root.settings.connections : []
                    RowLayout {
                        id: connection
                        required property var modelData
                        required property int index
                        Layout.fillWidth: true
                        spacing: Theme.spacing.medium
                        LogosText {
                            objectName: "connection" + connection.index
                            Layout.maximumWidth: root.width / 3
                            elide: Text.ElideRight
                            text: root.clean(connection.modelData.name)
                        }
                        LogosText {
                            objectName: "connectionState" + connection.index
                            Layout.fillWidth: true
                            color: Theme.palette.textSecondary
                            elide: Text.ElideRight
                            text: (({ up: "Connected", connecting: "Connecting…" })[connection.modelData.state] ?? "Can't be reached")
                                  // Whoever announced it chose its name.
                                  + (connection.modelData.address ? ", " + root.clean(connection.modelData.address) : "")
                        }
                        LogosButton {
                            objectName: "removeConnection" + connection.index
                            text: "Remove"
                            onClicked: root.act("remove_connection", [connection.modelData.name])
                        }
                    }
                }
                LogosSwitch {
                    objectName: "local"
                    visible: root.open
                    text: "Look for people in the local network"
                    checked: root.open && root.settings.local
                    onToggled: {
                        root.act("use_local_network", [checked])
                        // What the adapter says counts, not what was clicked.
                        checked = Qt.binding(() => root.open && root.settings.local)
                    }
                }

                LogosButton {
                    objectName: "moreServers"
                    visible: root.open && root.settings.connections.length > 0
                    text: root.more ? "Hide the servers" : "Connect to another server"
                    onClicked: root.more = !root.more
                }
                Heading {
                    visible: root.choosing
                    text: "Servers"
                }
                Note {
                    objectName: "sees"
                    visible: root.choosing
                    text: "Whoever runs a server sees your IP address, and when messages pass and to which address. They can't read them. "
                          + "Nothing connects until you press Connect."
                }
                Servers {
                    name: "ratspeaks"
                    title: "Run by Ratspeak"
                    model: root.choosing ? root.settings.servers.filter(s => s.runs_it === "ratspeak") : []
                    about: server => server.limits !== "" ? "Has stricter limits" : ""
                    onChosen: server => root.choose(server)
                }
                LogosNotice {
                    objectName: "limited"
                    Layout.fillWidth: true
                    severity: LogosNotice.Warning
                    shown: root.choosing && root.limited !== null
                    title: root.limited ? root.limited.name + " has limits" : ""
                    message: root.limited ? root.limited.limits : ""
                    actions: [
                        LogosButton {
                            objectName: "acceptLimits"
                            text: "Connect anyway"
                            onClicked: root.choose(root.limited)
                        },
                        LogosButton {
                            objectName: "refuseLimits"
                            text: "Cancel"
                            onClicked: root.limited = null
                        }
                    ]
                }
                Servers {
                    name: "communitys"
                    title: "Run by others in the community"
                    model: root.choosing ? root.settings.servers.filter(s => s.runs_it === "community") : []
                    about: server => server.place
                    onChosen: server => root.choose(server)
                }
                LogosText {
                    visible: root.choosing
                    text: "Another server"
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    font.weight: Theme.typography.weightBold
                }
                RowLayout {
                    visible: root.choosing
                    Layout.fillWidth: true
                    spacing: Theme.spacing.medium
                    LogosTextField {
                        id: server
                        objectName: "server"
                        Layout.fillWidth: true
                        placeholderText: "Its address, such as mesh.example.org:4242"
                    }
                    LogosButton {
                        objectName: "addConnection"
                        text: "Connect"
                        enabled: server.text.trim() !== ""
                        onClicked: root.act("add_connection", [server.text.trim()], () => { server.text = ""; root.more = false })
                    }
                }

                Heading {
                    visible: find.visible
                    text: "Find more servers"
                }
                Note {
                    visible: find.visible
                    text: "People who run a server can announce it. Most do so every few hours, so the list takes a while to fill. "
                          + "Anybody can announce one, under any name, and sees your IP address once you are connected to it."
                }
                LogosSwitch {
                    id: find
                    objectName: "find"
                    // It takes a connection to hear of others.
                    visible: root.open && (root.settings.connections.length > 0 || root.settings.discovery !== "off")
                    text: "List servers that others announce"
                    checked: root.open && root.settings.discovery !== "off"
                    onToggled: {
                        root.discover(checked ? "list" : "off")
                        checked = Qt.binding(() => root.open && root.settings.discovery !== "off")
                    }
                }
                LogosSwitch {
                    objectName: "join"
                    visible: find.visible && root.settings.discovery !== "off"
                    text: "Connect to up to 3 of them without asking"
                    checked: root.open && root.settings.discovery === "join"
                    onToggled: {
                        root.discover(checked ? "join" : "list")
                        checked = Qt.binding(() => root.open && root.settings.discovery === "join")
                    }
                }
                Note {
                    visible: root.open && root.settings.discovery === "join"
                    text: "It can be any server that passes on other people's messages, Ratspeak's Diamond too, which shuts out whoever "
                          + "has 50 others connected through them, or more than 20 connections from one IP address."
                }
                Servers {
                    name: "found"
                    model: root.open ? root.settings.found : []
                    about: server => server.address + (server.joined ? ", connected" : "")
                    onChosen: server => root.act("join_found", [server.id])
                }
                Note {
                    objectName: "foundNone"
                    visible: root.open && root.settings.discovery !== "off" && root.settings.found.length === 0
                    text: "No other servers found so far. You can leave this page; looking goes on."
                }

                Note {
                    objectName: "alone"
                    visible: root.alone
                    text: "Nobody can be reached yet, and nobody can reach you. Connect to a server first, or turn on the local network."
                }
                LogosButton {
                    objectName: "register"
                    visible: root.settings !== null && !root.settings.in_hub
                    text: "Add to Hurdling Cats"
                    variant: LogosButton.Variant.Primary
                    // Hurdling Cats may be asking already, at the top, and takes one request at a time.
                    onClicked: root.adding !== "" ? root.answer(true) : root.register()
                }
                Note {
                    objectName: "connected"
                    visible: text !== ""
                    text: root.settings !== null && root.settings.in_hub && !root.alone
                          ? "Hurdling Cats shows your Ratspeak chats. Paste somebody's address under New chat to write to them." : root.connected
                }

                Heading {
                    visible: root.settings !== null
                    text: "Good to know"
                }
                Note {
                    objectName: "limits"
                    visible: root.settings !== null
                    text: "Only you and the other person can read a message. Whoever runs a server you connect to sees your IP address, "
                          + "and sees when messages pass and to which address.\n\n"
                          + "Whoever knows your address can write to you. A name proves nothing, since people choose their own: "
                          + "compare addresses.\n\n"
                          + "Your address belongs to a key that is only on this computer, and there is no backup of it yet. If you lose "
                          + "this profile, you lose the address and your chats for good.\n\n"
                          + "Messages are encrypted on this computer. If it has no system keyring, the key lies in a file beside "
                          + "them. Any program that you run can read your messages and write as you while Ratspeak runs.\n\n"
                          + "This is not the Ratspeak app's own profile: if you use that too, you have another address there."
                }
            }
        }
    }
}
