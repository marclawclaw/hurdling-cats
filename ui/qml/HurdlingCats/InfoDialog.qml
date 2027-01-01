import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

// What is known of one message.
LogosDialog {
    id: root

    property var of: null
    property string who: ""

    function show(message, name) {
        of = message
        who = name
        open()
    }

    title: "Message info"
    focus: true
    preferredWidth: 420

    body: ColumnLayout {
        spacing: Theme.spacing.small
        LogosText { Layout.fillWidth: true; wrapMode: Text.Wrap; text: root.of ? Logic.fullTime(root.of.timestamp_ms) : "" }
        LogosText {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            visible: !!root.of && root.who !== Logic.clean(root.of.sender.address)
            text: root.who
        }
        LogosCopyableText {
            Layout.fillWidth: true
            text: root.of ? Logic.clean(root.of.sender.address) : ""
            copyText: root.of ? root.of.sender.address : ""
            textItem.wrapMode: TextEdit.WrapAnywhere
        }
        LogosText {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            visible: text !== ""
            color: Theme.palette.textSecondary
            text: root.of ? Logic.sentLabel(root.of.sent, true).text : ""
        }
        LogosText {
            objectName: "infoDisappears"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            visible: text !== ""
            color: Theme.palette.textSecondary
            text: Logic.vanishing(root.of)
        }
    }

    rightActions: [
        LogosButton { objectName: "infoClose"; text: "Close"; compact: true; onClicked: root.close() }
    ]
}
