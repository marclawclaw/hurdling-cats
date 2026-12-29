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
    // The adapter chose it, so it may not be nothing or a text of its own.
    readonly property string protocol: asked ? Logic.named(asked.info.protocol).slice(0, 40) || Logic.clean(asked.module) : ""

    signal connected()

    title: !asked ? "" : refused ? "Can't connect " + protocol : "Connect " + protocol + "?"
    preferredWidth: 480
    closePolicy: Popup.CloseOnEscape
    onAskedChanged: {
        if (!asked)
            return close()
        open()
        // Else the button pressed last time has the keyboard, and a stray key would connect this one.
        contentItem.forceActiveFocus()
    }
    onRejected: store.answerConfirm(false)

    body: ColumnLayout {
        spacing: Theme.spacing.small
        LogosText {
            objectName: "confirmText"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: root.refused ? Theme.palette.error : Theme.palette.text
            text: !root.asked ? "" : root.refused ? root.asked.refusal
                : "Hurdling Cats will read and send in all " + root.protocol + " chats, for the accounts it has now and later."
        }
        LogosText {
            objectName: "confirmModule"
            Layout.fillWidth: true
            wrapMode: Text.WrapAnywhere
            color: Theme.palette.textSecondary
            font.pixelSize: Theme.typography.secondaryText
            text: !root.asked ? "" : "Module: " + Logic.clean(root.asked.module) + " · Asked by: "
                  + (root.asked.requester === null ? "you, with Add account" : Logic.clean(root.asked.requester))
        }
        LogosText {
            visible: !!root.asked && !root.refused
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Theme.palette.textSecondary
            font.pixelSize: Theme.typography.secondaryText
            text: "Names aren't signed, so connect only what you installed yourself."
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
