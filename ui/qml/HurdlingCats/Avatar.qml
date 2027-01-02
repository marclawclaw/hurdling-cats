import QtQuick

import Logos.Theme
import Logos.Controls

// Who a person is or what a place is, at a glance: see Logic.face. The name is always beside it.
Rectangle {
    id: root

    required property var face
    property int size: 32
    // {name, icon} of the protocol to mark it with, or null.
    property var protocol: null

    implicitWidth: size
    implicitHeight: size
    radius: face.shape === "person" ? size / 2 : size / 4
    color: Tints.fill(face.tint)

    LogosText {
        anchors.centerIn: parent
        text: root.face.letter
        color: Tints.of(root.face.tint)
        font.pixelSize: Math.round(root.size * 0.45)
        font.weight: Theme.typography.weightBold
        Accessible.ignored: true
    }
    Loader {
        anchors.centerIn: parent
        active: root.face.letter === ""
        sourceComponent: Glyph {
            name: root.face.shape === "person" ? "person" : "group"
            size: Math.round(root.size * 0.6)
            color: Tints.of(root.face.tint)
        }
    }
    Loader {
        x: parent.width - width + 4
        y: parent.height - height + 3
        active: !!root.protocol
        sourceComponent: ProtocolBadge { objectName: "protocolBadge"; protocol: root.protocol; size: root.size < 28 ? 12 : 14 }
    }
}
