import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

// Starts the Logos Chat account and manages its groups. The adapter does the work and holds the
// state; this shows `settings` as it is, and reads it again whenever told.
Rectangle {
    id: root

    readonly property string adapter: "hurdling_cats_logos_module"
    // Basecamp's `logos`; tests put their own here.
    property var bridge: logos

    // The adapter's answer to `settings`, or null before the first.
    property var settings: null
    // Why the last thing asked was refused.
    property string refused: ""
    property bool unreachable: false
    // How connecting to Hurdling Cats went.
    property string connected: ""
    // The chat.account.add request waiting for an account, or "", and who asks.
    property string adding: ""
    property string asker: ""
    // Whether an account was already there when the request came.
    property bool accountWasThere: false

    readonly property bool ready: settings !== null && settings.running && settings.address !== null
    readonly property bool busy: settings !== null && settings.busy
    readonly property var groups: settings ? settings.groups : []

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
            if (adding !== "" && !accountWasThere && ready)
                answer(true)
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
        interval: root.ready && !root.busy ? 30000 : 3000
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
            root.accountWasThere = root.ready
            root.adding = requestId
        }
    }

    component Fact: LogosFormField {
        property alias text: value.text
        LogosText {
            id: value
            wrapMode: Text.Wrap
            verticalAlignment: Text.AlignVCenter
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
                title: "Logos Chat"
                subtitle: "Your Logos Chat account in Hurdling Cats"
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
                    title: root.asker + " asks for a Logos Chat account"
                    message: root.accountWasThere ? "Use the account below?" : "It is told once the account has started."
                    actions: [
                        LogosButton {
                            objectName: "useAccount"
                            visible: root.accountWasThere
                            enabled: root.ready
                            text: "Use this account"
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
                    message: root.unreachable ? "The Logos Chat adapter is not answering."
                           : root.refused || (root.settings ? root.clean(root.settings.error) : "")
                    shown: message !== ""
                }

                Note {
                    visible: root.settings === null
                    text: "Starting…"
                }

                LogosFormLayout {
                    objectName: "account"
                    visible: root.ready
                    Layout.fillWidth: true
                    rightActions: [
                        LogosButton {
                            objectName: "setName"
                            text: "Save name"
                            enabled: !root.busy && ownName.text.trim() !== "" && ownName.text.trim() !== ownName.known
                            onClicked: root.act("set_name", [ownName.text.trim()])
                        }
                    ]

                    LogosFormField {
                        label: "Your name"
                        help: "Public: anyone with your address can see it, and every name you had. It can be replaced but not removed."
                        LogosTextField {
                            id: ownName
                            objectName: "ownName"
                            readonly property string known: root.settings ? root.clean(root.settings.name) : ""
                            // News must not take away what is being typed.
                            onKnownChanged: text = known
                        }
                    }
                    LogosFormField {
                        label: "Your address"
                        help: "Give it to people who should be able to write to you."
                        LogosCopyableText {
                            objectName: "address"
                            text: root.ready ? root.clean(root.settings.address) : ""
                        }
                    }
                    Fact {
                        objectName: "network"
                        label: "Network"
                        text: !root.settings ? "" : root.settings.preset ? root.clean(root.settings.preset) : "Chosen by another app"
                    }
                    Fact {
                        objectName: "connection"
                        label: "State"
                        text: !root.settings ? ""
                            : ({ online: "Connected", connecting: "Connecting…" })[root.settings.connection.type]
                              || root.clean(root.settings.connection.value)
                    }
                }

                LogosFormLayout {
                    visible: root.settings !== null && (!root.settings.running || root.settings.connection.type === "offline")
                    Layout.fillWidth: true
                    rightActions: [
                        LogosButton {
                            objectName: "start"
                            text: root.ready ? "Try again" : "Start account"
                            variant: LogosButton.Variant.Primary
                            enabled: !root.busy
                            onClicked: root.act("start", [network.currentText])
                        }
                    ]
                    LogosFormField {
                        label: "Network"
                        help: "logos.test also needs an RLN membership. Everyone you talk to has to be on the same one."
                        LogosComboBox {
                            id: network
                            objectName: "preset"
                            // Kept across news, which brings a new model each time.
                            property string chosen: ""
                            model: root.settings ? root.settings.presets : []
                            onActivated: index => chosen = root.settings.presets[index]
                            onModelChanged: currentIndex = root.settings
                                ? Math.max(0, root.settings.presets.indexOf(chosen || root.settings.preset)) : -1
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
                    text: root.settings && root.settings.in_hub ? "Hurdling Cats shows your Logos chats." : root.connected
                }

                LogosFormLayout {
                    visible: root.ready
                    Layout.fillWidth: true
                    rightActions: [
                        LogosButton {
                            objectName: "createGroup"
                            text: "Create group"
                            enabled: !root.busy && groupName.text.trim() !== ""
                            onClicked: {
                                root.act("create_group", [groupName.text.trim()])
                                groupName.text = ""
                            }
                        }
                    ]
                    LogosFormField {
                        label: "New group"
                        help: "Everyone in it sees the name."
                        LogosTextField {
                            id: groupName
                            objectName: "groupName"
                        }
                    }
                }

                LogosFormLayout {
                    visible: root.ready && root.groups.length > 0
                    Layout.fillWidth: true
                    rightActions: [
                        LogosButton {
                            objectName: "invite"
                            text: "Invite"
                            enabled: !root.busy && group.currentIndex >= 0 && invitee.text.trim() !== ""
                            onClicked: root.act("invite", [root.groups[group.currentIndex].id, invitee.text.trim()])
                        }
                    ]
                    LogosFormField {
                        label: "Group"
                        LogosComboBox {
                            id: group
                            objectName: "group"
                            // Kept by id: a new model would otherwise move the choice to another group.
                            property string chosen: ""
                            model: root.groups.map(g => root.clean(g.name) + " (" + g.members + (g.joining ? ", " + g.joining + " joining" : "") + ")")
                            onActivated: index => chosen = root.groups[index].id
                            onModelChanged: currentIndex = Math.max(root.groups.findIndex(g => g.id === chosen), root.groups.length ? 0 : -1)
                        }
                    }
                    LogosFormField {
                        label: "Address to invite"
                        help: "Joining takes about two minutes. One invite at a time."
                        LogosTextField {
                            id: invitee
                            objectName: "invitee"
                        }
                    }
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
                    text: "Every restart of Logos Chat ends your chats: start new ones to go on. If only the other person "
                          + "restarted, your chat looks open, but what you send in it is lost.\n\n"
                          + "Nobody is told whether you read their messages. Messages are kept on this computer without "
                          + "real encryption.\n\n"
                          + "If the Logos Chat app is installed in this profile, it shares this account and its chats."
                }
                RowLayout {
                    visible: root.ready && root.settings.ended > 0
                    spacing: Theme.spacing.small
                    LogosButton {
                        objectName: "deleteEnded"
                        // Asks once more in place.
                        property bool sure: false
                        text: sure ? "Delete them for good" : "Delete ended chats (" + (root.settings ? root.settings.ended : 0) + ")…"
                        enabled: !root.busy
                        onClicked: {
                            if (sure)
                                root.act("delete_ended", [])
                            sure = !sure
                        }
                    }
                    LogosButton {
                        objectName: "keepEnded"
                        visible: parent.children[0].sure
                        text: "Keep them"
                        onClicked: parent.children[0].sure = false
                    }
                }

                LogosSpinner {
                    objectName: "busy"
                    Layout.alignment: Qt.AlignHCenter
                    visible: root.busy
                    running: visible
                }
            }
        }
    }
}
