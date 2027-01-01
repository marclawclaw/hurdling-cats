import QtQuick
import QtQuick.Dialogs
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

// Starts the Logos Chat account. The adapter does the work and holds the state; this shows `settings` as it is, and reads it again whenever told.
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

    readonly property bool ready: settings !== null && settings.running && settings.identities.length > 0
    readonly property var networks: settings ? settings.networks : { private: null, joined: [], after_restart: false }
    readonly property string networkName: networks.private ? clean(networks.private.name) : "Logos' public network"
    readonly property var identities: settings ? settings.identities : []
    // Whether one of them has to be started again.
    readonly property bool broken: identities.some(function (i) { return !!i.error })
    readonly property bool busy: settings !== null && settings.busy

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
            else {
                const why = unreachable ? "" : clean(reply.error.message)
                refused = why.charAt(0).toUpperCase() + why.slice(1)
            }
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

    // The identities in order. Only what differs is changed, so that news doesn't take away what is being typed.
    ListModel { id: addresses }
    onIdentitiesChanged: {
        for (var i = addresses.count - 1; i >= 0; --i)
            if (!identities.some(function (x) { return x.address === addresses.get(i).address }))
                addresses.remove(i)
        identities.forEach(function (x, at) {
            if (at >= addresses.count || addresses.get(at).address !== x.address)
                addresses.insert(at, { address: x.address })
        })
    }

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
            // Basecamp gives the module's name.
            root.asker = requesterName === "hurdling_cats_ui" ? "Hurdling Cats" : requesterName ? root.clean(requesterName) : "Another app"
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

    component Heading: LogosText {
        font.weight: Theme.typography.weightBold
    }

    component Note: LogosText {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        color: Theme.palette.textSecondary
    }

    // One of our identities: its name and address, and how to be rid of it.
    component Identity: LogosFormLayout {
        id: identity
        required property var who
        objectName: "identity"
        Layout.fillWidth: true
        rightActions: [
            LogosButton {
                objectName: "remove"
                visible: !!identity.who && !identity.who.primary && !removing.visible
                text: "Remove…"
                enabled: !root.busy
                onClicked: removing.visible = true
            },
            LogosButton {
                objectName: "setName"
                text: "Save name"
                enabled: !root.busy && ownName.text.trim() !== "" && ownName.text.trim() !== ownName.known
                onClicked: root.act("set_name", [identity.who.address, ownName.text.trim()])
            }
        ]

        Heading {
            objectName: "identityName"
            visible: root.identities.length > 1
            text: identity.who ? root.clean(identity.who.name) || "Without a name" : ""
        }
        LogosText {
            objectName: "identityNote"
            visible: text !== ""
            wrapMode: Text.Wrap
            color: identity.who && identity.who.error ? Theme.palette.error : Theme.palette.textSecondary
            text: !identity.who ? ""
                : identity.who.error ? "It didn't start: " + root.clean(identity.who.error)
                : identity.who.temporary ? "Throwaway: it and its chats are erased when you close Basecamp." : ""
        }
        LogosFormField {
            label: "Your name"
            help: "Public: anyone with your address can see it, and every name you had. It can be replaced but not removed."
            LogosTextField {
                id: ownName
                objectName: "ownName"
                readonly property string known: identity.who ? root.clean(identity.who.name) : ""
                // News must not take away what is being typed.
                onKnownChanged: text = known
            }
        }
        LogosFormField {
            label: "Your address"
            help: "Give it to people who should be able to write to you."
            LogosCopyableText {
                objectName: "address"
                text: identity.who ? root.clean(identity.who.address) : ""
                // Without spaces, and as wide as the window or wider.
                textItem.wrapMode: TextEdit.WrapAnywhere
            }
        }
        ColumnLayout {
            id: removing
            objectName: "removing"
            visible: false
            spacing: Theme.spacing.small
            Note {
                text: "Its key and its chats are erased from this computer, for good. Nobody is told, and it stays a member of its groups "
                      + "unless you leave them first. Its address and name stay in Logos' directory."
            }
            RowLayout {
                spacing: Theme.spacing.small
                LogosButton {
                    objectName: "removeForGood"
                    text: "Erase it for good"
                    enabled: !root.busy
                    onClicked: {
                        removing.visible = false
                        root.act("remove_identity", [identity.who.address])
                    }
                }
                LogosButton {
                    objectName: "keepIdentity"
                    text: "Keep it"
                    onClicked: removing.visible = false
                }
            }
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
                           : (!joining.visible && root.refused) || (root.settings ? root.clean(root.settings.error) : "")
                    shown: message !== ""
                }

                Note {
                    visible: root.settings === null
                    text: "Starting…"
                }

                Repeater {
                    model: addresses
                    Identity {
                        required property string address
                        who: root.identities.find(function (i) { return i.address === address }) || null
                        visible: root.ready && who !== null
                    }
                }

                LogosButton {
                    objectName: "newIdentity"
                    visible: root.ready && !making.visible
                    text: "New identity…"
                    enabled: !root.busy
                    onClicked: making.open()
                }
                LogosFormLayout {
                    id: making
                    objectName: "making"
                    // How many there were when it was asked for, or -1.
                    property int before: -1

                    function open() {
                        newName.text = ""
                        throwaway.checked = false
                        before = -1
                        visible = true
                    }

                    visible: false
                    Layout.fillWidth: true
                    rightActions: [
                        LogosButton {
                            objectName: "cancelIdentity"
                            text: "Cancel"
                            enabled: !root.busy
                            onClicked: making.visible = false
                        },
                        LogosButton {
                            objectName: "makeIdentity"
                            text: "Make identity"
                            variant: LogosButton.Variant.Primary
                            enabled: !root.busy
                            onClicked: {
                                making.before = root.identities.length
                                root.act("new_identity", [newName.text.trim(), throwaway.checked])
                            }
                        }
                    ]

                    Connections {
                        target: root
                        function onSettingsChanged() {
                            if (making.before >= 0 && !root.busy && root.identities.length > making.before)
                                making.visible = false
                        }
                    }

                    Heading { text: "New identity" }
                    LogosFormField {
                        label: "Name"
                        help: "Optional, and public like the name above. Use another one if nobody should see that both are you."
                        LogosTextField {
                            id: newName
                            objectName: "newName"
                        }
                    }
                    LogosFormField {
                        label: "Throwaway"
                        help: "It and its chats are never saved on this computer. Names you give to people stay."
                        RowLayout {
                            LogosSwitch {
                                id: throwaway
                                objectName: "throwaway"
                                Accessible.name: "Throwaway: erased when you close Basecamp"
                            }
                            LogosText {
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                                text: throwaway.checked ? "Erased when you close Basecamp" : "Kept until you remove it"
                            }
                        }
                    }
                    Note {
                        text: "Each identity has its own address and chats. All share one connection to the network, so whoever runs "
                              + "the computers you connect to can still tell that they belong together."
                    }
                }

                Heading {
                    visible: root.settings !== null
                    Layout.topMargin: Theme.spacing.medium
                    text: "Network"
                }
                LogosNotice {
                    objectName: "afterRestart"
                    Layout.fillWidth: true
                    shown: root.networks.after_restart
                    title: "Restart Basecamp to go to " + root.networkName
                    message: "Until then you stay where you are. Each network has its own address and chats: those you have now are "
                             + "here again when you come back to this one."
                }
                LogosFormLayout {
                    visible: root.ready
                    Layout.fillWidth: true
                    Fact {
                        objectName: "network"
                        label: "Network"
                        // While another one still runs, the notice above says which comes next.
                        visible: !root.networks.after_restart
                        text: !root.settings ? "" : root.networks.private ? root.networkName + " (private)"
                            : root.settings.preset ? root.clean(root.settings.preset) : "Chosen by another app"
                    }
                    Fact {
                        objectName: "connection"
                        label: "State"
                        // The rest of it is said under the switch.
                        readonly property bool heldBack: !!root.settings && ["after_restart", "failed"].includes(root.settings.hiding.type)
                        text: !root.settings ? "" : heldBack ? "Sending nothing, see below"
                            : ({ online: "Connected", connecting: "Connecting…" })[root.settings.connection.type]
                              || root.clean(root.settings.connection.value)
                    }
                }

                LogosFormLayout {
                    visible: root.settings !== null && !root.networks.after_restart
                             && (!root.settings.running || root.settings.connection.type === "offline" || root.broken)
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
                        visible: !root.networks.private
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

                Note {
                    objectName: "privateText"
                    visible: !!root.networks.private && !root.networks.after_restart
                    text: "You reach only people on this network, and nobody outside can reach you. Whoever runs it sees your IP address, whom "
                          + "you look up and when you write, but not what. Whoever has the invitation can join."
                }
                Flow {
                    visible: root.settings !== null && !joining.visible
                    Layout.fillWidth: true
                    spacing: Theme.spacing.small
                    LogosButton {
                        objectName: "joinNetwork"
                        text: "Join a private network…"
                        enabled: !root.busy
                        onClicked: joining.open()
                    }
                    LogosButton {
                        id: passOn
                        objectName: "copyInvitation"
                        property bool copied: false
                        visible: !!root.networks.private
                        text: copied ? "Copied" : "Copy the invitation"
                        onClicked: {
                            root.refused = ""
                            root.ask("invitation", [], function (text) {
                                clipboard.text = text
                                clipboard.selectAll()
                                clipboard.copy()
                                clipboard.text = ""
                                copied = true
                                copiedFor.restart()
                            })
                        }
                        Timer { id: copiedFor; interval: 3000; onTriggered: passOn.copied = false }
                        TextEdit { id: clipboard; visible: false; textFormat: TextEdit.PlainText }
                    }
                    Repeater {
                        // The networks to go to from here, Logos' own among them.
                        model: [{ id: "", name: "Logos' public network" }].concat(root.networks.joined)
                            .filter(function (n) { return n.id !== (root.networks.private ? root.networks.private.id : "") })
                        LogosButton {
                            required property var modelData
                            objectName: "useNetwork"
                            text: "Go to " + root.clean(modelData.name)
                            enabled: !root.busy
                            onClicked: root.act("use_network", [modelData.id])
                        }
                    }
                }
                LogosFormLayout {
                    id: joining
                    objectName: "joining"
                    // What the invitation says, once it was read.
                    property var found: null

                    function open() {
                        root.refused = ""
                        found = null
                        pasted.text = ""
                        visible = true
                    }

                    function read(method, from) {
                        root.refused = ""
                        root.ask(method, [from], function (preview) { joining.found = preview })
                    }

                    visible: false
                    Layout.fillWidth: true
                    rightActions: [
                        LogosButton {
                            objectName: "cancelJoining"
                            text: "Cancel"
                            onClicked: { root.refused = ""; joining.visible = false }
                        },
                        LogosButton {
                            objectName: "openInvitation"
                            visible: !joining.found
                            text: "Open a file…"
                            onClicked: invitationFile.open()
                        },
                        LogosButton {
                            objectName: "readInvitation"
                            visible: !joining.found
                            text: "Continue"
                            variant: LogosButton.Variant.Primary
                            enabled: pasted.text.trim() !== ""
                            onClicked: joining.read("read_invitation", pasted.text)
                        },
                        LogosButton {
                            objectName: "join"
                            visible: !!joining.found
                            text: "Join"
                            variant: LogosButton.Variant.Primary
                            enabled: !root.busy
                            onClicked: {
                                root.refused = ""
                                root.ask("join", [joining.found.text], function () {
                                    joining.visible = false
                                    root.refresh()
                                })
                            }
                        }
                    ]

                    Heading {
                        objectName: "joiningTitle"
                        text: joining.found ? "Join " + root.clean(joining.found.name) + "?" : "Join a private network"
                    }
                    Note {
                        visible: !joining.found
                        text: "A family or community can run a network of its own. Whoever runs it gives you an invitation."
                    }
                    LogosFormField {
                        visible: !joining.found
                        label: "Invitation"
                        help: "Paste its text here, or open the file."
                        LogosTextField {
                            id: pasted
                            objectName: "invitation"
                        }
                    }
                    LogosNotice {
                        // Here, as the top of the page can be out of sight.
                        objectName: "joiningError"
                        Layout.fillWidth: true
                        severity: LogosNotice.Error
                        message: root.refused
                        shown: message !== ""
                    }
                    Fact {
                        objectName: "hosts"
                        visible: !!joining.found
                        label: "Runs on"
                        text: joining.found ? root.clean(joining.found.hosts.join(", ")) : ""
                    }
                    Note {
                        objectName: "joiningText"
                        visible: !!joining.found
                        text: !joining.found ? "" : [
                            joining.found.known
                                ? "You joined this network before, and your address and chats there are still here. If the computers above are new "
                                  + "to you, make sure that the invitation comes from whoever runs it."
                                : "You get a new address there, and reach only people on that network.",
                            "Whoever runs it sees your IP address, whom you look up and when you write, but not what. "
                                + (joining.found.private_lookups ? "" : "So do others on the way, such as your internet provider."),
                            "You are on one network at a time. Your chats elsewhere stay on this computer until you go back."
                        ].join("\n\n")
                    }
                }
                FileDialog {
                    id: invitationFile
                    title: "Choose an invitation"
                    nameFilters: ["Invitations (*.json)", "All files (*)"]
                    onAccepted: joining.read("open_invitation", decodeURIComponent(String(selectedFile).replace(/^file:\/\//, "")))
                }

                RowLayout {
                    visible: root.settings !== null && (!root.networks.private || root.settings.hide)
                    Layout.fillWidth: true
                    spacing: Theme.spacing.medium
                    LogosText {
                        Layout.fillWidth: true
                        text: "Hide where you write from"
                    }
                    LogosSwitch {
                        id: hide
                        objectName: "hide"
                        Accessible.name: "Hide where you write from"
                        Accessible.description: hideText.text
                        // Pressing it ends a binding, so it follows the settings by hand: a refusal puts it back.
                        function follow() { checked = !!root.settings && root.settings.hide }
                        onToggled: root.act("hide", [checked])
                        Component.onCompleted: follow()
                        Connections {
                            target: root
                            function onSettingsChanged() { hide.follow() }
                            function onRefusedChanged() { hide.follow() }
                            function onUnreachableChanged() { hide.follow() }
                        }
                    }
                }
                LogosText {
                    objectName: "hiding"
                    readonly property string state: root.settings ? root.settings.hiding.type : "off"
                    visible: text !== ""
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    color: state === "on" ? Theme.palette.success : state === "starting" ? Theme.palette.textSecondary : Theme.palette.warning
                    text: ({
                        on: "On: your messages only go out through other computers.",
                        starting: "It starts together with the network.",
                        after_restart: "Not yet: it starts when you restart Basecamp. Until then, what you write in Logos Chat isn't sent.",
                        failed: "Not working, so nothing is sent: " + root.clean(root.settings ? root.settings.hiding.value : "").replace(/\.$/, "")
                                + ". Restart Basecamp to try again.",
                        still_on: "Still on: it stops when you restart Basecamp."
                    })[state] || ""
                }
                Note {
                    id: hideText
                    objectName: "hideText"
                    visible: hide.visible
                    text: "While it is on, your messages take a route through other computers, so that it is hard to see which IP address they "
                          + "come from. They arrive more slowly, and if no route is free they aren't sent. You can't start a chat with people who "
                          + "use other chat apps, or invite them.\n\n"
                          + "Receiving messages and looking people up still show your IP address to others."
                }

                LogosButton {
                    objectName: "register"
                    Layout.topMargin: Theme.spacing.medium
                    visible: root.ready && !root.settings.in_hub
                    text: "Add to Hurdling Cats"
                    variant: LogosButton.Variant.Primary
                    onClicked: root.register()
                }
                Note {
                    objectName: "connected"
                    Layout.topMargin: shownAlone ? Theme.spacing.medium : 0
                    readonly property bool shownAlone: root.settings !== null && root.settings.in_hub
                    visible: text !== ""
                    text: shownAlone ? "Hurdling Cats shows your Logos chats." : root.connected
                }

                Heading {
                    visible: root.ready
                    Layout.topMargin: Theme.spacing.medium
                    text: "Good to know"
                }
                Note {
                    objectName: "limits"
                    visible: root.ready
                    text: "Chats and groups go on after you restart Basecamp. What was written to you meanwhile is fetched, as long as the "
                          + "network still has it.\n\n"
                          + "If somebody restarts Logos' own Chat app, what you send is lost until they write to you.\n\n"
                          + "Groups only work with people who use Hurdling Cats, not yet with Logos' own Chat app. Changes to a group "
                          + "take about two minutes.\n\n"
                          + "Pictures, files and voice messages only work with people who use Hurdling Cats too, in this version or a later one. "
                          + "At most 40 KB fits: a small picture, or 50 seconds of speech.\n\n"
                          + "Nobody is told whether you read their messages. Messages are kept on this computer without "
                          + "real encryption.\n\n"
                          + "These identities are separate from the one in Logos' own Chat app."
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
