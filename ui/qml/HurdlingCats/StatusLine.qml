import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// A thin line under the header: what is wrong or new here, and perhaps what to do about it.
Rectangle {
    id: root

    property string text: ""
    property string action: ""
    property int margin: Theme.spacing.large
    property color textColor: Theme.palette.textSecondary

    signal activated()

    implicitHeight: Math.max(28, row.implicitHeight + Theme.spacing.small)
    color: Theme.palette.surfaceRecessed

    RowLayout {
        id: row
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        anchors.leftMargin: root.margin
        anchors.rightMargin: root.margin
        spacing: Theme.spacing.medium
        LogosText {
            Layout.fillWidth: true
            Layout.maximumWidth: implicitWidth + 1
            text: root.text
            wrapMode: Text.Wrap
            color: root.textColor
            font.pixelSize: Theme.typography.secondaryText
        }
        LogosLink {
            visible: root.action !== ""
            text: root.action
            labelItem.font.pixelSize: Theme.typography.secondaryText
            onActivated: root.activated()
        }
        Item { Layout.fillWidth: true }
    }
}
