import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

// Logs the Matrix adapter in and out. The adapter does the work and holds the state; this shows
// `settings` as it is, and reads it again whenever told.
Rectangle {
    id: root

    readonly property string adapter: "hurdling_cats_matrix_module"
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
        if (settings.login.step === "ready")
            return settings.login.method
        return settings.login.step
    }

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
                title: "Matrix"
                subtitle: "Your Matrix account in Hurdling Cats"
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
                    title: root.asker + " asks for a Matrix account"
                    message: root.accountWasThere ? "Use the account below?" : "It is told once you have logged in."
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
                    message: root.unreachable ? "The Matrix adapter is not answering."
                           : root.refused || (root.settings ? root.clean(root.settings.error) : "")
                    shown: message !== ""
                }
                LogosNotice {
                    objectName: "keyInFile"
                    Layout.fillWidth: true
                    severity: LogosNotice.Warning
                    shown: root.settings !== null && root.settings.key_in === "file"
                    title: "This account is barely protected on this computer"
                    message: "There is no system keyring here, so the key that encrypts your login and messages lies in a "
                             + "file beside them. Any program you run, and anyone who gets hold of your files or a backup, "
                             + "can read your messages and use your account."
                }
            }

            Loader {
                Layout.fillWidth: true
                sourceComponent: ({
                    starting: starting, server: server, password: password, oauth: oauth,
                    approve: approve, account: present, shut: shut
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
        id: server
        LogosFormLayout {
            rightActions: [
                LogosButton {
                    objectName: "discover"
                    text: "Continue"
                    variant: LogosButton.Variant.Primary
                    enabled: !root.busy && address.text.trim() !== ""
                    onClicked: root.act("discover", [address.text.trim()])
                }
            ]
            leftActions: [
                LogosButton {
                    visible: root.busy
                    text: "Cancel"
                    onClicked: root.act("cancel_login")
                }
            ]
            LogosFormField {
                label: "Matrix id"
                help: "Or only the server's name, such as example.org."
                LogosTextField {
                    id: address
                    objectName: "address"
                    placeholderText: "@you:example.org"
                }
            }
        }
    }

    Component {
        id: password
        LogosFormLayout {
            rightActions: [
                LogosButton {
                    objectName: "login"
                    text: "Log in"
                    variant: LogosButton.Variant.Primary
                    enabled: !root.busy && user.text !== "" && secret.text !== ""
                    onClicked: {
                        var typed = secret.text
                        secret.text = ""
                        root.act("login_password", [user.text, typed])
                    }
                }
            ]
            leftActions: [
                LogosButton {
                    text: root.busy ? "Cancel" : "Other server"
                    onClicked: root.act("cancel_login")
                }
            ]
            LogosText {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: "Your password goes to " + root.clean(root.settings.login.homeserver) + " and is not kept."
            }
            LogosFormField {
                label: "User name"
                LogosTextField {
                    id: user
                    objectName: "user"
                    Component.onCompleted: text = root.settings.login.user
                }
            }
            LogosFormField {
                label: "Password"
                LogosTextField {
                    id: secret
                    objectName: "password"
                    echoMode: TextInput.Password
                }
            }
        }
    }

    Component {
        id: oauth
        LogosFormLayout {
            rightActions: [
                LogosButton {
                    objectName: "loginOauth"
                    text: "Log in with a browser"
                    variant: LogosButton.Variant.Primary
                    enabled: !root.busy
                    onClicked: root.act("login_oauth")
                }
            ]
            leftActions: [
                LogosButton {
                    text: root.busy ? "Cancel" : "Other server"
                    onClicked: root.act("cancel_login")
                }
            ]
            LogosText {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: root.clean(root.settings.login.homeserver) + " logs you in on its own page, in your browser. "
                      + "Hurdling Cats never sees your password."
            }
        }
    }

    Component {
        id: approve
        LogosFormLayout {
            leftActions: [
                LogosButton {
                    objectName: "cancelLogin"
                    text: "Cancel"
                    onClicked: root.act("cancel_login")
                }
            ]
            // Basecamp opens no web pages for apps.
            LogosText {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: "Copy this address into your browser, log in there, and check that the page shows the same code. "
                      + "Then come back: this page goes on by itself."
            }
            LogosFormField {
                label: "Address"
                LogosCopyableText {
                    objectName: "url"
                    text: root.clean(root.settings.login.url)
                }
            }
            LogosFormField {
                label: "Code"
                LogosCopyableText {
                    objectName: "code"
                    text: root.clean(root.settings.login.code)
                }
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
            readonly property var verification: account.verification || ({ step: "" })
            readonly property bool locked: account.verified === false || account.recovery === "needed"
            property bool leaving: false

            Heading { text: "Account" }
            LogosFormField {
                label: "Your address"
                help: "Give it to people who should be able to write to you."
                LogosCopyableText {
                    objectName: "id"
                    text: root.clean(form.account.id)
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
            Row {
                visible: form.account.state.type === "offline"
                LogosButton {
                    objectName: "tryNow"
                    text: "Try now"
                    onClicked: root.act("retry")
                }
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
                text: (root.clean(form.account.device_name) || "No name") + " (" + root.clean(form.account.device) + "), logged in with "
                      + (form.account.method === "oauth" ? "a browser" : "a password")
            }
            Fact {
                objectName: "verified"
                label: "Verified"
                text: form.account.verified === true ? "Yes: your contacts can trust this device"
                    : form.account.verified === false ? "No: contacts may see a warning, or not send to this device"
                    : "Not known yet"
            }

            LogosNotice {
                objectName: "verification"
                Layout.fillWidth: true
                shown: form.verification.step !== ""
                severity: form.verification.step === "failed" ? LogosNotice.Error : LogosNotice.Info
                title: ({
                    asked: "Another device asks to verify", waiting: "Waiting for the other device", compare: "Do both devices show these emoji?",
                    matched: "Waiting for the other device", failed: "Not verified"
                })[form.verification.step] || ""
                message: ({
                    asked: root.clean(form.verification.device) + " is logged in to your account. Go on only if you started this there.",
                    waiting: "Accept it in the other Matrix app you are logged in to.",
                    compare: "The same ones, in the same order. If they differ, someone may be interfering.",
                    matched: "Say that they match on the other device too.",
                    failed: root.clean(form.verification.why)
                })[form.verification.step] || ""
                actions: [
                    LogosButton {
                        objectName: "acceptVerification"
                        visible: form.verification.step === "asked"
                        text: "Go on"
                        variant: LogosButton.Variant.Primary
                        onClicked: root.act("verify")
                    },
                    LogosButton {
                        objectName: "match"
                        visible: form.verification.step === "compare"
                        text: "They match"
                        variant: LogosButton.Variant.Primary
                        onClicked: root.act("verify_match", [true])
                    },
                    LogosButton {
                        objectName: "noMatch"
                        visible: form.verification.step === "compare"
                        text: "They don't match"
                        onClicked: root.act("verify_match", [false])
                    },
                    LogosButton {
                        objectName: "cancelVerification"
                        visible: form.verification.step !== "compare"
                        text: form.verification.step === "failed" ? "Close" : "Cancel"
                        onClicked: root.act("verify_cancel")
                    }
                ]
            }
            Flow {
                objectName: "emoji"
                Layout.fillWidth: true
                visible: form.verification.step === "compare"
                spacing: Theme.spacing.large
                Repeater {
                    model: form.verification.emoji || []
                    ColumnLayout {
                        required property var modelData
                        LogosText {
                            Layout.alignment: Qt.AlignHCenter
                            text: modelData.symbol
                            font.pixelSize: 2 * Theme.typography.titleText
                        }
                        LogosText {
                            Layout.alignment: Qt.AlignHCenter
                            text: modelData.name
                        }
                    }
                }
            }
            Row {
                visible: form.account.verified === false && form.verification.step === ""
                LogosButton {
                    objectName: "verify"
                    enabled: form.account.state.type !== "offline"
                    text: "Verify with another device"
                    onClicked: root.act("verify")
                }
            }
            LogosFormField {
                visible: form.locked
                label: "Recovery key"
                help: form.account.recovery === "none"
                    ? "Your account has none. You can set one up in another Matrix app you are logged in to, such as Element, then enter it here."
                    : "It verifies this device and fetches the keys of your old messages. It is not kept."
                LogosTextField {
                    id: recoveryKey
                    objectName: "recoveryKey"
                    echoMode: TextInput.Password
                }
            }
            Row {
                visible: form.locked
                LogosButton {
                    objectName: "recover"
                    enabled: !root.busy && recoveryKey.text.trim() !== ""
                    text: "Use recovery key"
                    onClicked: {
                        var typed = recoveryKey.text
                        recoveryKey.text = ""
                        root.act("recover", [typed])
                    }
                }
            }
            Note {
                objectName: "keyInKeyring"
                visible: root.settings !== null && root.settings.key_in === "keyring"
                text: "Your login and messages are encrypted on this computer, with the key in the system keyring."
            }

            Heading { text: "Privacy" }
            LogosSwitch {
                objectName: "receipts"
                text: "Send read receipts"
                checked: form.account.receipts === true
                onToggled: {
                    root.act("set_receipts", [checked])
                    // What the adapter says counts, not what was clicked.
                    checked = Qt.binding(() => form.account.receipts === true)
                }
            }
            Note { text: "When off, nobody is told what you have read. Your other devices still are." }

            Heading { text: "Network" }
            Fact {
                objectName: "homeserver"
                label: "Homeserver"
                text: root.clean(form.account.homeserver)
            }

            Heading { text: "Groups" }
            LogosFormField {
                label: "New room"
                help: "Encrypted and by invitation only. Your server and everyone in it see the name."
                LogosTextField {
                    id: roomName
                    objectName: "roomName"
                }
            }
            LogosFormField {
                label: "Invite"
                help: "Matrix addresses, with spaces between them. You can leave this empty."
                LogosTextField {
                    id: invite
                    objectName: "invite"
                    placeholderText: "@friend:example.org"
                }
            }
            Row {
                LogosButton {
                    objectName: "createRoom"
                    enabled: !root.busy && roomName.text.trim() !== ""
                    text: "Create room"
                    onClicked: {
                        root.refused = ""
                        root.ask("create_room", [roomName.text, invite.text], function () {
                            roomName.text = ""
                            invite.text = ""
                            root.refresh()
                        })
                    }
                }
            }

            Heading { text: "Good to know" }
            Note {
                objectName: "limits"
                text: "Pictures and files show as their names only. There is room for one Matrix account here."
            }

            Heading { text: "Leave" }
            Row {
                visible: !form.leaving
                LogosButton {
                    objectName: "logOut"
                    enabled: !root.busy
                    text: "Log out…"
                    onClicked: form.leaving = true
                }
            }
            LogosNotice {
                objectName: "logOutSection"
                Layout.fillWidth: true
                shown: form.leaving
                severity: LogosNotice.Warning
                title: "Log out?"
                message: "This removes your account and its messages from this computer. Without your recovery key or another "
                         + "logged-in device, encrypted messages can't be read again.\n\"Remove anyway\" is for when the server "
                         + "can't be reached: then end this session from another Matrix app."
                actions: [
                    LogosButton { objectName: "confirmLogOut"; text: "Log out"; enabled: !root.busy; onClicked: root.act("log_out", [false]) },
                    LogosButton { objectName: "forceLogOut"; text: "Remove anyway"; enabled: !root.busy; onClicked: root.act("log_out", [true]) },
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
                    onClicked: shutForm.sure ? root.act("log_out", [true]) : shutForm.sure = true
                }
            ]
            LogosText {
                objectName: "why"
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: root.clean(root.account ? root.account.id : "") + " can't be opened. "
                      + root.clean(root.account ? root.account.state.value : "")
            }
            LogosText {
                visible: shutForm.sure
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: "Removing deletes the account's messages from this computer. The session stays open on the server: end it from another Matrix app."
            }
        }
    }
}
