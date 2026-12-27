import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// The smallest settings app a chat protocol needs:
//   1. it depends on its adapter module, so that opening it loads the adapter;
//   2. a button asks Hurdling Cats to connect the adapter (`chat.adapter.register`);
//   3. it answers `chat.account.add` with {module} once an account is ready.
// A real one has a login where this one has a ready-made account.
Rectangle {
    id: root

    readonly property string adapter: "hurdling_cats_mock_module"

    property string protocol: ""
    property string address: ""
    property string status: ""
    // The chat.account.add request waiting for the person, or "".
    property string adding: ""

    // Adapters answer {"ok": value} as a string, which the bridge quotes once more.
    function ask(method, done) {
        logos.callModuleAsync(adapter, method, [], function (payload) {
            var reply = JSON.parse(payload)
            if (typeof reply === "string")
                reply = JSON.parse(reply)
            if (reply.ok !== undefined)
                done(reply.ok)
            else
                status = "The adapter is not answering."
        })
    }

    function load() {
        ask("provider_info", function (info) { protocol = info.protocol })
        ask("accounts", function (accounts) { address = accounts.length ? accounts[0].address : "" })
    }

    function register() {
        status = "Waiting for Hurdling Cats..."
        logos.request("chat.adapter.register", { module: adapter }, function (res) {
            status = res.ok ? "Connected to Hurdling Cats."
                   : res.error === "cancelled" ? "Not connected: you cancelled."
                   : res.error === "unavailable" ? "Hurdling Cats is not installed."
                   : "Hurdling Cats did not connect it (" + res.error + ")."
        })
    }

    function answer(yes) {
        var request = adding
        adding = ""
        logos.respond(request, yes, yes ? { module: adapter } : null, yes ? "" : "cancelled")
    }

    color: Theme.palette.background
    Component.onCompleted: load()

    Connections {
        target: logos

        function onIntentRequested(requestId, intent, params, requesterName) {
            if (intent !== "chat.account.add")
                return
            if (root.adding !== "")
                logos.respond(root.adding, false, null, "cancelled")
            root.adding = requestId
        }
    }

    ColumnLayout {
        anchors.centerIn: parent
        width: Math.min(420, parent.width - Theme.spacing.large * 2)
        spacing: Theme.spacing.medium

        LogosText {
            Layout.fillWidth: true
            text: (root.protocol || "Mock") + " settings"
            font.pixelSize: 20
            font.weight: Theme.typography.weightBold
        }
        LogosText {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Theme.palette.textSecondary
            text: root.address ? "Signed in as " + root.address + ". This is a test adapter: it keeps everything "
                                 + "in memory and sends nothing anywhere."
                               : "Starting the adapter..."
        }

        RowLayout {
            visible: root.adding !== ""
            LogosButton {
                objectName: "useAccount"
                text: "Use this account"
                variant: LogosButton.Variant.Primary
                enabled: root.address !== ""
                onClicked: root.answer(true)
            }
            LogosButton {
                text: "Cancel"
                onClicked: root.answer(false)
            }
        }
        LogosButton {
            objectName: "register"
            visible: root.adding === ""
            text: "Add to Hurdling Cats"
            variant: LogosButton.Variant.Primary
            enabled: root.address !== ""
            onClicked: root.register()
        }
        LogosText {
            objectName: "status"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: root.status
        }
    }
}
