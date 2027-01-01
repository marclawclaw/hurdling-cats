import QtQuick

import Logos.Theme
import Logos.Controls

// Stands beside a person whose address was compared with the one they have: see VerifyDialog.
Row {
    id: root

    // Where there is no room for the word, the pointer brings it up.
    property bool said: false
    readonly property string text: "Verified"

    spacing: 4
    Accessible.role: Accessible.StaticText
    Accessible.name: text

    Glyph {
        id: glyph
        anchors.verticalCenter: parent.verticalCenter
        name: "verified"
        size: 14
        color: Theme.palette.success
        HoverHandler { id: over }
        Loader {
            active: over.hovered && !root.said
            sourceComponent: LogosToolTip { parent: glyph; text: root.text; visible: true; placement: 7 }
        }
    }
    LogosText {
        anchors.verticalCenter: parent.verticalCenter
        visible: root.said
        text: root.text
        color: Theme.palette.success
        font.pixelSize: Theme.typography.secondaryText
        Accessible.ignored: true
    }
}
