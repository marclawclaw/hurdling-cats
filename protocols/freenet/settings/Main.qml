import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

// Which Freenet node to use, and our name in its rooms. The adapter does the work and holds the state; this shows
// `settings` as it is, and reads it again whenever told.
Rectangle {
    id: root

    readonly property string adapter: "hurdling_cats_freenet_module"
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

    readonly property bool ready: settings !== null && settings.open
    readonly property string node: ready ? clean(settings.node) : ""
    readonly property bool online: ready && settings.state.type === "online"
    // The node that comes with Hurdling Cats, or null if the person chose another.
    readonly property var ownNode: ready && settings.own_node ? settings.own_node : null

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

    function act(method, args) {
        refused = ""
        ask(method, args, refresh)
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
        interval: root.ready ? 30000 : 3000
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
                title: "Freenet"
                subtitle: "River rooms in Hurdling Cats"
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
                    title: root.asker + " asks to show your River rooms"
                    message: "They are the rooms you join with an invitation or make yourself."
                    actions: [
                        LogosButton {
                            objectName: "allow"
                            enabled: root.ready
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
                    message: root.unreachable ? "The Freenet adapter is not answering." : root.refused
                    shown: message !== ""
                }
                LogosNotice {
                    objectName: "shut"
                    Layout.fillWidth: true
                    severity: LogosNotice.Error
                    shown: root.settings !== null && !root.settings.open && root.settings.state.type === "attention"
                    title: "Your rooms can't be opened"
                    message: shown ? root.clean(root.settings.state.value) : ""
                    actions: [
                        LogosButton {
                            objectName: "retry"
                            text: "Try again"
                            onClicked: root.act("retry", [])
                        }
                    ]
                }
                LogosNotice {
                    objectName: "outdated"
                    Layout.fillWidth: true
                    severity: LogosNotice.Warning
                    shown: root.ready && root.settings.outdated
                    title: "Update Hurdling Cats"
                    message: "River has changed how rooms work, in a way that this version doesn't know. You can read your "
                             + "rooms, and write again after an update."
                }
                LogosNotice {
                    objectName: "keyInFile"
                    Layout.fillWidth: true
                    severity: LogosNotice.Warning
                    shown: root.ready && root.settings.key_in === "file"
                    title: "Your rooms are barely protected on this computer"
                    message: "No system keyring can be reached, so the key that encrypts your rooms lies in a file "
                             + "beside them. Any program you run, and anyone who gets hold of your files or a backup, "
                             + "can read your messages and write as you.\n\n"
                             + "Hurdling Cats uses GNOME Keyring or KWallet where it can. In a container, such as podman's, it "
                             + "needs a way to them: see \"Keyring\" in the README. Then open Basecamp again, and the key "
                             + "moves there by itself."
                }
                LogosNotice {
                    objectName: "noNode"
                    Layout.fillWidth: true
                    shown: root.ready && root.settings.state.type === "offline"
                    title: root.node === "" ? "Freenet can't connect" : "No Freenet node answers at " + root.node
                    message: root.node !== "" ? "Start that node, or clear its address below and save, to use the one that comes with Hurdling Cats."
                           : (root.ownNode && root.ownNode.problem ? root.clean(root.ownNode.problem) + "\n\n" : "")
                             + "Hurdling Cats keeps trying."
                }

                Note {
                    visible: root.settings === null || (!root.ready && root.settings.state.type === "connecting")
                    text: "Starting…"
                }

                LogosFormLayout {
                    objectName: "account"
                    visible: root.ready
                    Layout.fillWidth: true
                    rightActions: [
                        LogosButton {
                            objectName: "save"
                            text: "Save"
                            enabled: nickname.changed || address.changed
                            onClicked: {
                                if (nickname.changed)
                                    root.act("set_nickname", [nickname.text.trim()])
                                if (address.changed)
                                    root.act("set_node", [address.text.trim()])
                            }
                        }
                    ]

                    LogosFormField {
                        label: "State"
                        LogosText {
                            objectName: "state"
                            text: !root.ready ? ""
                                : root.online ? (root.ownNode ? "Connected to Freenet" : "Connected to your node")
                                : root.settings.state.type === "offline" ? "No connection"
                                : root.ownNode && root.ownNode.state === "stopped" ? "Starts when Hurdling Cats shows your rooms"
                                : "Connecting…"
                        }
                    }
                    LogosFormField {
                        label: "Your name in rooms"
                        help: "The people in all your rooms see it. In a public room, so can anyone."
                        LogosTextField {
                            id: nickname
                            objectName: "nickname"
                            readonly property string known: root.ready ? root.clean(root.settings.nickname) : ""
                            readonly property bool changed: text.trim() !== "" && text.trim() !== known
                            // News must not take away what is being typed.
                            onKnownChanged: text = known
                        }
                    }
                    LogosFormField {
                        label: "Another Freenet node"
                        help: "Leave this empty to use the one that comes with Hurdling Cats. Another has to be on this "
                              + "computer, such as 127.0.0.1:7509."
                        LogosTextField {
                            id: address
                            objectName: "node"
                            readonly property string known: root.node
                            readonly property bool changed: text.trim() !== known
                            onKnownChanged: text = known
                        }
                    }
                }

                LogosButton {
                    objectName: "register"
                    visible: root.ready && !root.settings.in_hub
                    text: "Add to Hurdling Cats"
                    variant: LogosButton.Variant.Primary
                    onClicked: root.register()
                }
                Note {
                    objectName: "connected"
                    visible: text !== ""
                    text: root.settings && root.settings.in_hub ? "Hurdling Cats shows your River rooms. Make a room there, or paste an invitation under New chat." : root.connected
                }

                LogosText {
                    visible: root.ready
                    Layout.topMargin: Theme.spacing.medium
                    text: "Good to know"
                    font.weight: Theme.typography.weightBold
                }
                Note {
                    objectName: "limits"
                    visible: root.ready
                    text: "Freenet has no servers: a program on this computer, the node, is part of the network while "
                          + "Hurdling Cats shows your rooms. It passes on and keeps other people's data, in up to 5 GB, and "
                          + "the computers it connects to see your IP address.\n\n"
                          + "An invitation lets in whoever uses it first, and whoever sees it can read the room with it. Send it "
                          + "to one person, privately. It can't be taken back.\n\n"
                          + "Rooms you make are private: only their members can read them. Freenet still shows anyone how many "
                          + "members a room has and when they write. A public room can be read by anyone. The owner of a room "
                          + "can remove people from it.\n\n"
                          + "River keeps the newest 100 messages of a room, and reactions, edits and deletions count too. "
                          + "Hurdling Cats keeps all it has seen, encrypted on this computer.\n\n"
                          + "You are somebody else in every room, with a key that is only here. If you leave a room, or lose "
                          + "this profile, you need a new invitation. If you made the room, nobody can manage it after that."
                }
            }
        }
    }
}
