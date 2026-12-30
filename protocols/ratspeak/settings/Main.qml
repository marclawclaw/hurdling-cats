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

    LogosScrollView {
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
                                  ?? (root.named ? "Add a connection below" : "Choose your name to start")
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
                    text: "Ratspeak has no servers of its own. Connect to a Reticulum server that somebody you trust runs, or that "
                          + "the people you want to write to use. The local network needs no server."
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
                            text: root.clean(connection.modelData.name)
                        }
                        LogosText {
                            objectName: "connectionState" + connection.index
                            Layout.fillWidth: true
                            color: Theme.palette.textSecondary
                            text: ({ up: "Connected", connecting: "Connecting…" })[connection.modelData.state] ?? "Can't be reached"
                        }
                        LogosButton {
                            objectName: "removeConnection" + connection.index
                            text: "Remove"
                            onClicked: root.act("remove_connection", [connection.modelData.name])
                        }
                    }
                }
                RowLayout {
                    visible: root.open
                    Layout.fillWidth: true
                    spacing: Theme.spacing.medium
                    LogosTextField {
                        id: server
                        objectName: "server"
                        Layout.fillWidth: true
                        placeholderText: "Server, such as mesh.example.org:4242"
                    }
                    LogosButton {
                        objectName: "addConnection"
                        text: "Add"
                        enabled: server.text.trim() !== ""
                        onClicked: root.act("add_connection", [server.text.trim()], () => server.text = "")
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
                    objectName: "register"
                    visible: root.settings !== null && !root.settings.in_hub
                    text: "Add to Hurdling Cats"
                    variant: LogosButton.Variant.Primary
                    onClicked: root.register()
                }
                Note {
                    objectName: "connected"
                    visible: text !== ""
                    text: root.settings !== null && root.settings.in_hub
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
