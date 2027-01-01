import QtQuick

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

// An address to compare: groups of four, four to a line, so that two people see the same lines and can read them aloud.
Grid {
    id: root

    property string address: ""
    property bool grouped: true
    property int size: Theme.typography.primaryText
    readonly property string text: Logic.clean(address)

    columns: grouped ? 4 : 1
    columnSpacing: size
    rowSpacing: Theme.spacing.tiny
    Accessible.role: Accessible.StaticText
    Accessible.name: text

    Repeater {
        model: root.grouped ? Logic.blocks(root.text) : [root.text]
        LogosText {
            required property string modelData
            objectName: "block"
            width: root.grouped ? implicitWidth : root.width
            wrapMode: Text.WrapAnywhere
            text: modelData
            font.family: Theme.typography.mono
            font.pixelSize: root.size
            Accessible.ignored: true
        }
    }
}
