import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

// Signs a Discord account in and out, the person's own or a bot's. The adapter does the work and holds the state; this shows `settings`
// as it is, and reads it again whenever told.
Rectangle {
    id: root

    readonly property string adapter: "hurdling_cats_discord_module"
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
    readonly property bool busy: settings !== null && settings.busy
    readonly property bool inHub: settings !== null && settings.in_hub
    readonly property string condition: account ? account.state.type : ""
    // Signed in, whether or not Discord can be reached now.
    readonly property bool ready: condition === "online" || condition === "offline"
    // The person asked to replace the token.
    property bool replacing: false
    // Which kind of account to sign in: "person", "bot", or "" before the choice.
    property string choice: ""
    readonly property string kind: account ? (account.person ? "person" : "bot") : choice
    readonly property bool asPerson: kind === "person"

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

    // Events sent while the adapter starts are lost, and none says that Hurdling Cats has connected.
    Timer {
        interval: 3000
        repeat: true
        running: root.settings === null || root.unreachable || root.busy || root.condition === "connecting"
                 || (root.connected !== "" && !root.inHub)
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

    component Heading: LogosText {
        Layout.fillWidth: true
        Layout.topMargin: Theme.spacing.medium
        font.weight: Theme.typography.weightBold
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
                title: "Discord"
                subtitle: "Your Discord account in Hurdling Cats"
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
                    title: root.asker + " asks for a Discord account"
                    message: root.accountWasThere ? "Use the account below?" : "It is told once you are signed in."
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
                    message: root.unreachable ? "The Discord adapter is not answering."
                           : root.refused || (root.settings ? root.clean(root.settings.error) : "")
                    shown: message !== ""
                }

                Note {
                    visible: root.settings === null
                    text: "Starting…"
                }

                Heading {
                    visible: root.settings !== null
                    text: "Account"
                }
                Note {
                    visible: root.settings !== null && root.account === null
                    text: "There are two ways to sign in."
                }
                ColumnLayout {
                    visible: root.settings !== null && root.account === null
                    spacing: Theme.spacing.small
                    LogosRadioButton {
                        objectName: "choosePerson"
                        text: "As yourself: your servers, friends and messages. Against Discord's rules"
                        checked: root.choice === "person"
                        onClicked: root.choice = "person"
                    }
                    LogosRadioButton {
                        objectName: "chooseBot"
                        text: "As a bot: only servers it is invited to. Allowed by Discord"
                        checked: root.choice === "bot"
                        onClicked: root.choice = "bot"
                    }
                }
                LogosNotice {
                    objectName: "asPerson"
                    Layout.fillWidth: true
                    severity: LogosNotice.Warning
                    shown: root.settings !== null && root.asPerson
                    title: root.account ? "Discord may close this account" : "Discord may close your account for this"
                    message: "Discord's rules forbid signing in to your own account with any app but its own. It may ask you to verify "
                             + "the account, lock it, or close it for good. Best try with an account that you can afford to lose. "
                             + "Hurdling Cats doesn't hide what it is from Discord."
                }
                LogosNotice {
                    objectName: "asBot"
                    Layout.fillWidth: true
                    shown: root.settings !== null && root.kind === "bot"
                    title: "This signs in as a bot, not as you"
                    message: "A bot sees the servers it is invited to and the direct messages people send to it. It doesn't see "
                             + "your own servers, friends or messages, and what you write appears under the bot's name."
                }

                LogosFormLayout {
                    objectName: "account"
                    visible: root.account !== null
                    Layout.fillWidth: true

                    LogosFormField {
                        label: "Signed in as"
                        LogosCopyableText {
                            objectName: "address"
                            text: root.account ? root.clean(root.account.address) : ""
                        }
                    }
                    Fact {
                        objectName: "state"
                        label: "State"
                        text: ({ "": "", online: "Connected", connecting: "Connecting…" })[root.condition]
                              ?? root.clean(root.account.state.value)
                    }
                    Fact {
                        objectName: "limited"
                        visible: root.account !== null && root.account.limited !== null
                        label: "Limit"
                        text: visible ? "Discord is making this account wait " + root.clean(root.account.limited) + ". It goes on by itself." : ""
                    }
                    Fact {
                        objectName: "servers"
                        visible: root.condition === "online"
                        label: "Servers"
                        text: !visible ? "" : root.account.servers.map(root.clean).join(", ") || (root.asPerson ? "None" : "None yet. Use the link below.")
                    }
                }
                RowLayout {
                    visible: root.condition === "attention" || root.condition === "offline"
                    LogosButton {
                        objectName: "retry"
                        text: "Try again"
                        enabled: !root.busy
                        onClicked: root.act("retry", [])
                    }
                    LogosButton {
                        objectName: "replace"
                        visible: root.condition === "attention" && !root.replacing
                        text: "Enter a new token"
                        onClicked: root.replacing = true
                    }
                }

                Note {
                    objectName: "steps"
                    visible: root.settings !== null && root.account === null && root.choice === "bot"
                    text: "1. Open discord.com/developers/applications in your browser and create an application.\n"
                          + "2. On its \"Bot\" page, turn on \"Message Content Intent\" and save. Without it Discord doesn't let the bot connect.\n"
                          + "3. On the same page, press \"Reset Token\", copy the token and enter it here.\n"
                          + "4. Once signed in, a link to add the bot to a server appears here."
                }
                Note {
                    objectName: "personSteps"
                    visible: root.settings !== null && root.asPerson && (root.account === null || root.replacing)
                    text: "Discord has no sign-in for other apps, so you copy the token that your browser uses:\n"
                          + "1. In a private window of your browser on a computer, open discord.com/app and log in.\n"
                          + "2. Press F12, open the \"Network\" tab, and click any channel in Discord.\n"
                          + "3. In the list, click a line that starts with \"messages\". Under \"Request Headers\", copy the value of \"Authorization\".\n"
                          + "4. Enter it here. Then close the window without logging out: logging out ends the token."
                }
                LogosCheckbox {
                    id: understood
                    objectName: "understood"
                    visible: root.settings !== null && root.account === null && root.asPerson
                    text: "I know that Discord may close my account for this"
                }
                LogosFormLayout {
                    visible: root.settings !== null && root.kind !== "" && (root.account === null || root.replacing && root.condition === "attention")
                    Layout.fillWidth: true
                    rightActions: [
                        LogosButton {
                            objectName: "signIn"
                            text: "Sign in"
                            variant: LogosButton.Variant.Primary
                            enabled: !root.busy && token.text.trim() !== "" && (!understood.visible || understood.checked)
                            onClicked: {
                                var typed = token.text.trim()
                                token.text = ""
                                understood.checked = false
                                root.replacing = false
                                root.act(root.asPerson ? "sign_in_as_person" : "sign_in", [typed])
                            }
                        }
                    ]
                    LogosFormField {
                        label: root.asPerson ? "Your account's token" : "Bot token"
                        help: root.asPerson ? "Whoever has it can do anything in your account, without your password. Never paste it anywhere else, whoever asks."
                                            : "Whoever has it controls the bot. It isn't shown again. Never enter your password here."
                        LogosTextField {
                            id: token
                            objectName: "token"
                            echoMode: TextInput.Password
                        }
                    }
                }

                LogosFormLayout {
                    visible: root.account !== null && !root.asPerson
                    Layout.fillWidth: true
                    LogosFormField {
                        label: "Add it to a server"
                        help: "Open this link in your browser. You need the \"Manage Server\" permission there. It asks only to see "
                              + "channels, read and send messages, write in and start threads, and react."
                        LogosCopyableText {
                            objectName: "invite"
                            text: root.account ? root.clean(root.account.invite || "") : ""
                        }
                    }
                }

                Heading {
                    visible: root.account !== null
                    text: "Hurdling Cats"
                }
                RowLayout {
                    visible: root.account !== null && !root.inHub
                    LogosButton {
                        objectName: "register"
                        text: "Add to Hurdling Cats"
                        variant: LogosButton.Variant.Primary
                        onClicked: root.register()
                    }
                }
                Note {
                    objectName: "connected"
                    visible: root.account !== null && text !== ""
                    text: root.inHub ? "Connected" : root.connected
                }

                Heading {
                    visible: root.settings !== null
                    text: "Security"
                }
                LogosNotice {
                    objectName: "tokenInFile"
                    Layout.fillWidth: true
                    severity: LogosNotice.Warning
                    shown: root.settings !== null && root.settings.token_in === "file"
                    title: "The token is barely protected on this computer"
                    message: "There is no system keyring here, so the token " + (root.account ? "lies" : "will lie") + " unencrypted in a "
                             + "file. Any program you run, and anyone who gets hold of your files or a backup, can use the account."
                }
                Note {
                    objectName: "tokenInKeyring"
                    visible: root.settings !== null && root.settings.token_in === "keyring"
                    text: root.account ? "The token is in the system keyring." : "The token will be kept in the system keyring."
                }
                Note {
                    visible: root.settings !== null
                    text: "Discord isn't end-to-end encrypted: Discord can read every message. None are saved on this computer."
                }

                Heading {
                    visible: root.account !== null
                    text: "Privacy"
                }
                Note {
                    visible: root.account !== null
                    text: root.asPerson ? "Discord has no read receipts. You may show as online while this is connected. What you read here is marked read in Discord's own apps too."
                                        : "Discord has no read receipts. Others see the bot as online while it is connected."
                }

                Heading {
                    visible: root.account !== null
                    text: "Limits"
                }
                Note {
                    objectName: "limits"
                    visible: root.account !== null
                    text: root.asPerson ? "Images and files show as names only, and there are no calls. New chats can be started only with friends, as Discord "
                                          + "takes others for spam. If Discord asks for a captcha or to verify the account, do that in its own app. "
                                          + "Muted servers aren't quieter here yet."
                                        : "Images and files show as names only. A bot can't write first to someone who shares no server with it. "
                          + "If someone writes to it for the first time while Hurdling Cats is closed, that chat appears only when they write again."
                }

                Heading {
                    visible: root.account !== null
                    text: "Leave"
                }
                RowLayout {
                    visible: root.account !== null && !leave.shown
                    LogosButton {
                        objectName: "disconnect"
                        text: "Disconnect…"
                        enabled: !root.busy
                        onClicked: leave.asked = true
                    }
                }
                LogosNotice {
                    id: leave
                    property bool asked: false
                    objectName: "disconnectSection"
                    Layout.fillWidth: true
                    shown: asked && root.account !== null
                    severity: LogosNotice.Warning
                    title: root.asPerson ? "Disconnect this account?" : "Disconnect this bot?"
                    message: root.asPerson ? "This deletes its token from this computer. To make the token useless everywhere, end that session in Discord "
                                             + "under Settings > Devices, or change your password."
                                           : "This deletes its token and what you have read from this computer. The bot stays in its servers. To make "
                             + "the token useless everywhere, reset it in the developer portal."
                    actions: [
                        LogosButton {
                            objectName: "confirmDisconnect"
                            text: "Disconnect"
                            enabled: !root.busy
                            onClicked: {
                                leave.asked = false
                                root.act("disconnect", [])
                            }
                        },
                        LogosButton {
                            objectName: "stay"
                            text: "Cancel"
                            onClicked: leave.asked = false
                        }
                    ]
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
