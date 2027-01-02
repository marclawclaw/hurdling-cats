import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Icons

// Every row of the list but a chat: spaces with their sections and channels, headings, and what opens more.
Item {
    id: root

    required property var row
    property var protocol: null
    readonly property bool space: row.type === "space"
    readonly property bool heading: row.type === "heading"
    // Rows that open and close.
    readonly property bool opens: row.open !== undefined

    implicitHeight: Theme.touch ? Theme.size.touchTarget : space || row.type === "found" || row.type === "start" ? 32 : 28

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: Theme.spacing.small + (root.row.level || 0) * 16 + (root.opens || root.heading || root.row.level ? 0 : 4)
        anchors.rightMargin: Theme.spacing.medium
        spacing: 4

        LogosIcon {
            visible: root.opens
            Layout.preferredWidth: 16
            Layout.preferredHeight: 16
            source: LogosIcons.arrowRight
            color: Theme.palette.textSecondary
            brightness: 1
            rotation: root.row.open ? 90 : 0
        }
        Loader {
            active: !!root.row.icon
            visible: active
            sourceComponent: Glyph { name: root.row.icon; size: 16; color: Theme.palette.textTertiary }
        }
        Loader {
            active: !!root.row.face
            visible: active
            Layout.rightMargin: root.protocol ? 6 : 4
            sourceComponent: Avatar { face: root.row.face; size: 20; protocol: root.protocol }
        }
        LogosText {
            objectName: "rowTitle"
            Layout.fillWidth: true
            Layout.leftMargin: root.heading ? 4 : 0
            text: root.row.title
            elide: Text.ElideRight
            font.pixelSize: root.heading || root.row.type === "section" ? Theme.typography.secondaryText
                                                                        : Theme.typography.primaryText
            font.weight: root.row.bold ? Theme.typography.weightBold
                       : root.space ? Theme.typography.weightMedium : Theme.typography.weightRegular
            color: root.row.type === "start" ? Theme.palette.primary
                 : root.space || root.row.bold || root.row.type === "found" ? Theme.palette.text
                 : root.row.grey || root.heading ? Theme.palette.textTertiary : Theme.palette.textSubtle
        }
        LogosIcon {
            visible: !!root.row.pinned
            Layout.preferredWidth: 12
            Layout.preferredHeight: 12
            source: Icons.pin
            color: Theme.palette.textTertiary
        }
        LogosIcon {
            visible: !!root.row.muted
            Layout.preferredWidth: 12
            Layout.preferredHeight: 12
            source: Icons.mute
            color: Theme.palette.textTertiary
        }
        LogosText {
            visible: text !== ""
            Layout.maximumWidth: root.width * 0.4
            text: root.row.extra || ""
            elide: Text.ElideRight
            color: Theme.palette.textTertiary
            font.pixelSize: 11
        }
        CountBadge {
            objectName: "rowBadge"
            badge: root.row.badge || ({ text: "", tone: "" })
        }
    }
}
