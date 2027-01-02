import QtQuick

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

// The protocol of a chat or space, at the corner of its avatar: the adapter's own icon, or else the first letter of its
// name. The pointer brings up the name, and a screen reader says it.
Rectangle {
    id: root

    // {name, icon}, as Logic.protocols has it.
    required property var protocol
    property int size: 14

    // The ring around it parts it from the avatar.
    width: size + 2
    height: size + 2
    radius: width * 0.3
    color: Theme.palette.background
    Accessible.role: Accessible.Graphic
    Accessible.name: protocol.name

    Rectangle {
        anchors.fill: parent
        anchors.margins: 1
        visible: picture.status !== Image.Ready
        radius: width * 0.25
        color: Theme.palette.surfaceContrast
        LogosText {
            objectName: "badgeLetter"
            anchors.centerIn: parent
            text: Logic.initial(root.protocol.name)
            font.pixelSize: Math.round(root.size * 0.7)
            font.weight: Theme.typography.weightBold
            Accessible.ignored: true
        }
    }
    Image {
        id: picture
        objectName: "badgeIcon"
        anchors.fill: parent
        anchors.margins: 1
        source: root.protocol.icon
        // Whatever size it has, no more of it is held.
        sourceSize: Qt.size(42, 42)
        fillMode: Image.PreserveAspectFit
        smooth: true
        mipmap: true
    }
    HoverHandler { id: over }
    Loader {
        active: over.hovered
        sourceComponent: LogosToolTip { parent: root; text: root.protocol.name; visible: true; placement: 7 }
    }
}
