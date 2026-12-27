import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

LogosDialog {
    id: root

    required property var store
    readonly property var asked: store.confirm
    readonly property bool refused: !!asked && asked.refusal !== ""

    signal connected()

    title: !asked ? "" : refused ? "Cannot connect this adapter" : "Connect this adapter?"
    preferredWidth: 480
    closePolicy: Popup.CloseOnEscape
    onAskedChanged: asked ? open() : close()
    onRejected: store.answerConfirm(false)

    body: ColumnLayout {
        spacing: Theme.spacing.small
        GridLayout {
            columns: 2
            columnSpacing: Theme.spacing.medium
            Layout.fillWidth: true
            LogosText { text: "Protocol"; color: Theme.palette.textSecondary }
            LogosText {
                objectName: "confirmProtocol"
                Layout.fillWidth: true
                wrapMode: Text.WrapAnywhere
                text: root.asked ? Logic.clean(root.asked.info.protocol) : ""
            }
            LogosText { text: "Module"; color: Theme.palette.textSecondary }
            LogosText {
                Layout.fillWidth: true
                wrapMode: Text.WrapAnywhere
                text: root.asked ? Logic.clean(root.asked.module) : ""
            }
            LogosText { text: "Asked by"; color: Theme.palette.textSecondary }
            LogosText {
                Layout.fillWidth: true
                wrapMode: Text.WrapAnywhere
                text: !root.asked ? "" : root.asked.requester === null ? "you, with Add account"
                                                                        : Logic.clean(root.asked.requester)
            }
        }
        LogosText {
            objectName: "confirmText"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: root.refused ? Theme.palette.error : Theme.palette.text
            text: !root.asked ? "" : root.refused ? root.asked.refusal
                : "Connecting lets Hurdling Cats read and send in this protocol's chats, for every account "
                  + "it has now or gets later."
        }
        LogosText {
            visible: !!root.asked && !root.refused
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Theme.palette.textSecondary
            font.pixelSize: Theme.typography.secondaryText
            text: "Module and app names are not signed. This records your choice; it does not prove who "
                  + "made the adapter."
        }
    }

    rightActions: [
        LogosButton {
            objectName: "confirmNo"
            text: root.refused ? "Close" : "Cancel"
            compact: true
            onClicked: root.store.answerConfirm(false)
        },
        LogosButton {
            objectName: "confirmYes"
            visible: !root.refused
            text: "Connect"
            compact: true
            variant: LogosButton.Variant.Primary
            onClicked: {
                root.store.answerConfirm(true)
                root.connected()
            }
        }
    ]
}
