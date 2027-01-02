import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

// Links the Signal adapter to a phone, and unlinks it. The adapter does the work and holds the state; this shows
// `settings` as it is, and reads it again whenever told.
Rectangle {
    id: root

    readonly property string adapter: "hurdling_cats_signal_module"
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

    readonly property var account: settings ? settings.account : null
    readonly property bool busy: settings !== null && settings.busy !== null
    readonly property string screen: {
        if (!settings)
            return "starting"
        if (account)
            return account.open ? "account" : account.state.type === "connecting" ? "starting" : "shut"
        return settings.busy === "linking" ? "linking" : "naming"
    }

    // Text from others: shown plain, on one line, and unable to reorder what is around it.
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
            if (adding !== "" && !accountWasThere && account && account.open)
                answer(true)
        })
    }

    function act(method, args) {
        refused = ""
        ask(method, args || [], refresh)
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
        interval: 3000
        repeat: true
        // Until Hurdling Cats has read our chats too, which we aren't told of.
        running: root.screen === "starting" || root.busy || (root.connected !== "" && !root.settings.in_hub)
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
            root.accountWasThere = root.account !== null
            root.adding = requestId
        }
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
                title: "Signal"
                subtitle: "Your Signal account in Hurdling Cats"
            }

            ColumnLayout {
                Layout.fillWidth: true
                Layout.leftMargin: Theme.pageMargin(root.width)
                Layout.rightMargin: Theme.pageMargin(root.width)
                spacing: Theme.spacing.medium

                LogosNotice {
                    objectName: "adding"
                    Layout.fillWidth: true
                    shown: root.adding !== ""
                    title: root.asker + " asks for a Signal account"
                    message: root.accountWasThere ? "Use the account below?" : "It is told once you have linked your phone."
                    actions: [
                        LogosButton {
                            objectName: "useAccount"
                            visible: root.accountWasThere
                            enabled: root.screen === "account"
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
                    message: root.unreachable ? "The Signal adapter is not answering."
                           : root.refused || (root.settings ? root.clean(root.settings.error) : "")
                    shown: message !== ""
                }
                LogosNotice {
                    objectName: "keyInFile"
                    Layout.fillWidth: true
                    severity: LogosNotice.Warning
                    shown: root.settings !== null && root.settings.key_in === "file"
                    title: "This account is barely protected on this computer"
                    message: "No system keyring can be reached, so the key that encrypts your keys and messages lies in a file "
                             + "beside them. Any program you run, and anyone who gets hold of your files or a backup, "
                             + "can read your messages and use your account.\n\n"
                             + "Hurdling Cats uses GNOME Keyring or KWallet where it can. In a container, such as podman's, it "
                             + "needs a way to them: see \"Keyring\" in the README. Then open Basecamp again, and the key "
                             + "moves there by itself."
                }
            }

            Loader {
                Layout.fillWidth: true
                sourceComponent: ({
                    starting: starting, naming: naming, linking: linking, account: present, shut: shut
                })[root.screen]
            }

            LogosSpinner {
                objectName: "busy"
                Layout.alignment: Qt.AlignHCenter
                Layout.bottomMargin: Theme.spacing.large
                visible: root.busy
                running: visible
            }
        }
    }

    Component {
        id: starting
        LogosFormLayout {
            LogosText {
                Layout.fillWidth: true
                text: "Starting…"
            }
        }
    }

    Component {
        id: naming
        LogosFormLayout {
            rightActions: [
                LogosButton {
                    objectName: "link"
                    text: "Show QR code"
                    variant: LogosButton.Variant.Primary
                    enabled: !root.busy && device.text.trim() !== ""
                    onClicked: root.act("link_device", [device.text.trim()])
                }
            ]
            LogosText {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: "This links Hurdling Cats to the Signal account on your phone, as Signal Desktop does. "
                      + "Your phone stays the main device. It can send your older messages here when you link it."
            }
            LogosNotice {
                objectName: "unofficial"
                Layout.fillWidth: true
                severity: LogosNotice.Warning
                title: "Not made or supported by Signal"
                message: "Signal may stop such apps from working at any time. Once linked, this computer can read what you "
                         + "receive and write as you."
            }
            LogosFormField {
                label: "Name of this device"
                help: "Your phone shows it in its list of linked devices."
                LogosTextField {
                    id: device
                    objectName: "device"
                    Component.onCompleted: text = "Hurdling Cats"
                }
            }
        }
    }

    Component {
        id: linking
        LogosFormLayout {
            leftActions: [
                LogosButton {
                    objectName: "cancelLink"
                    text: "Cancel"
                    onClicked: root.act("cancel_link")
                }
            ]
            LogosText {
                objectName: "how"
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: root.settings.link
                    ? "1. Open Signal on your phone.\n2. Go to Settings > Linked devices.\n3. Choose to link a new device, and scan this code."
                      + "\n4. If your phone asks, choose to transfer your message history. You can't do it later without linking again."
                      + "\n\nThe code changes about every minute. Only ever scan it from your own screen."
                    : "Waiting for Signal…"
            }
            LogosQrCode {
                objectName: "qr"
                Layout.alignment: Qt.AlignHCenter
                visible: text !== ""
                size: 300
                text: root.settings.link || ""
                Accessible.name: "QR code to scan with Signal on your phone"
                Accessible.description: ""
            }
        }
    }

    component Heading: LogosText {
        Layout.fillWidth: true
        Layout.topMargin: Theme.spacing.medium
        font.weight: Theme.typography.weightBold
        Accessible.role: Accessible.Heading
    }

    component Note: LogosText {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        color: Theme.palette.textSecondary
    }

    component Fact: LogosFormField {
        property alias text: value.text
        LogosText {
            id: value
            wrapMode: Text.Wrap
            verticalAlignment: Text.AlignVCenter
        }
    }

    Component {
        id: present
        LogosFormLayout {
            id: form
            readonly property var account: root.account || ({ state: {} })
            property bool leaving: false

            Heading { text: "Account" }
            LogosFormField {
                label: "Your number"
                help: "Give it to people who should be able to write to you."
                LogosCopyableText {
                    objectName: "phone"
                    text: root.clean(form.account.phone)
                }
            }
            Fact {
                objectName: "name"
                visible: text !== ""
                label: "Your name"
                text: root.clean(form.account.name)
            }
            Fact {
                objectName: "state"
                label: "State"
                text: ({ online: "Connected", connecting: "Connecting…" })[form.account.state.type]
                      || root.clean(form.account.state.value)
            }

            Note {
                objectName: "waiting"
                visible: form.account.waiting === true
                text: "Your phone hasn't yet said in which chats messages disappear. Until it does you can write to groups, but "
                      + "not to single people. Open Signal on your phone."
            }

            Heading { visible: history.visible; text: "Older messages" }
            Note {
                id: history
                objectName: "history"
                readonly property var past: form.account.history || ({})
                readonly property string again: " To try for them, unlink this device below and link it again, and choose on your phone to "
                                                + "transfer your message history. Unlinking removes the messages that are here now."
                visible: text !== ""
                text: ({
                    coming: "Your phone is sending your chats from before linking. Keep Signal open on it. You can write and read here meanwhile.",
                    here: "Your chats from before linking were taken from your phone.",
                    missing: "Your chats from before linking are not here. " + root.clean(past.value) + again,
                    not_asked: "Your chats from before linking are not here: this device was linked before Hurdling Cats could take them." + again
                })[past.type] || ""
            }

            Heading { text: "Hurdling Cats" }
            Row {
                visible: !root.settings || !root.settings.in_hub
                LogosButton {
                    objectName: "register"
                    text: "Add to Hurdling Cats"
                    variant: LogosButton.Variant.Primary
                    onClicked: root.register()
                }
            }
            Note {
                objectName: "connected"
                visible: text !== ""
                text: root.settings && root.settings.in_hub ? "Connected" : root.connected
            }

            Heading { text: "Security" }
            Fact {
                objectName: "device"
                label: "This device"
                text: root.clean(form.account.device) || "No name"
            }
            Note { text: "Safety numbers are not shown here, and you are not told when one changes. Compare them on your phone." }
            Note {
                objectName: "keyInKeyring"
                visible: root.settings !== null && root.settings.key_in === "keyring"
                text: "Your keys and messages are encrypted on this computer, with the key in the system keyring."
            }

            Heading { text: "Privacy" }
            Note {
                objectName: "receipts"
                text: (form.account.read_receipts ? "People you have written to see when you read their messages."
                                                  : "Nobody is told when you read their messages.")
                      + " This and link previews follow the settings of Signal on your phone. With previews on, "
                      + "sending a link makes this computer visit it."
            }

            Heading { text: "Network" }
            Note { text: "Connects to Signal's own servers." }

            Heading { text: "Groups" }
            Note { text: "Make, join, change and leave groups in Signal on your phone. They show here." }

            Heading { text: "Good to know" }
            Note {
                objectName: "limits"
                text: "Pictures are kept here with the chat, encrypted. Signal's servers keep them for some weeks only, so older ones "
                      + "from before linking can't be shown. Videos and other files show as their names only; stories and calls don't show. "
                      + "Disappearing messages are deleted here on time while the adapter runs, or else when it next starts."
            }
            Note {
                objectName: "licence"
                text: "The Signal adapter is free software under the AGPL-3.0, built on presage and libsignal. "
                      + "You may pass it on with its source, which comes with each release, and there is no warranty. It is not made or supported by Signal."
            }

            Heading { text: "Leave" }
            Row {
                visible: !form.leaving
                LogosButton {
                    objectName: "unlink"
                    enabled: !root.busy
                    text: "Unlink…"
                    onClicked: form.leaving = true
                }
            }
            LogosNotice {
                objectName: "unlinkSection"
                Layout.fillWidth: true
                shown: form.leaving
                severity: LogosNotice.Warning
                title: "Unlink this device?"
                message: "This removes your account and its messages from this computer. Your phone keeps its own.\nThen look at "
                         + "Settings > Linked devices in Signal on your phone, and remove this device if it is still there: always "
                         + "after \"Remove anyway\", which is for when Signal can't be reached."
                actions: [
                    LogosButton { objectName: "confirmUnlink"; text: "Unlink"; enabled: !root.busy; onClicked: root.act("unlink", [false]) },
                    LogosButton { objectName: "forceUnlink"; text: "Remove anyway"; enabled: !root.busy; onClicked: root.act("unlink", [true]) },
                    LogosButton { text: "Stay"; onClicked: form.leaving = false }
                ]
            }
        }
    }

    Component {
        id: shut
        LogosFormLayout {
            id: shutForm
            property bool sure: false
            rightActions: [
                LogosButton {
                    objectName: "retry"
                    text: "Try again"
                    variant: LogosButton.Variant.Primary
                    onClicked: root.act("retry")
                }
            ]
            leftActions: [
                LogosButton {
                    objectName: "remove"
                    text: shutForm.sure ? "Remove it for good" : "Remove…"
                    onClicked: shutForm.sure ? root.act("unlink", [true]) : shutForm.sure = true
                }
            ]
            LogosText {
                objectName: "why"
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: root.clean(root.account ? root.account.phone : "") + " can't be opened. "
                      + root.clean(root.account ? root.account.state.value : "")
            }
            LogosText {
                visible: shutForm.sure
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: "Removing deletes the account's messages from this computer. Then remove this device in Signal on your phone, under Settings > Linked devices."
            }
        }
    }
}
