import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

Item {
    id: root

    required property var store

    signal back()
    signal disconnectRequested(var adapter)

    function accountState(state) {
        switch (state.type) {
        case "online": return "Online"
        case "connecting": return "Connecting..."
        case "offline": return "Offline: " + Logic.clean(state.value)
        case "attention": return "Needs attention: " + Logic.clean(state.value)
        }
        return "Unknown state"
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: Theme.spacing.large
        spacing: Theme.spacing.medium

        RowLayout {
            Layout.fillWidth: true
            LogosButton {
                objectName: "adaptersBack"
                text: "Back"
                compact: true
                onClicked: root.back()
            }
            LogosText {
                Layout.fillWidth: true
                text: "Adapters"
                font.pixelSize: 18
                font.weight: Theme.typography.weightBold
            }
            LogosButton {
                objectName: "reconnectAll"
                visible: root.store.adapters.some(function (a) { return a.state === "not_running" })
                enabled: !root.store.reconnect
                text: root.store.reconnect ? "Reconnecting..." : "Reconnect"
                compact: true
                onClicked: root.store.startReconnect()
            }
            LogosButton {
                objectName: "addAccount"
                text: "Add account"
                variant: LogosButton.Variant.Primary
                compact: true
                onClicked: root.store.addAccount()
            }
        }

        LogosText {
            visible: root.store.adapters.length === 0
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Theme.palette.textSecondary
            text: "Nothing is connected. Install a protocol's settings app, then press Add account."
        }

        ListView {
            objectName: "adapterList"
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            spacing: Theme.spacing.medium
            boundsBehavior: Flickable.StopAtBounds
            model: root.store.adapters

            delegate: Rectangle {
                id: card
                required property var modelData
                objectName: "adapter:" + modelData.module
                width: ListView.view.width
                height: column.implicitHeight + Theme.spacing.medium * 2
                radius: Theme.spacing.radiusLarge
                color: Theme.palette.surfaceRaised

                ColumnLayout {
                    id: column
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: Theme.spacing.medium
                    spacing: Theme.spacing.small

                    RowLayout {
                        Layout.fillWidth: true
                        LogosText {
                            Layout.fillWidth: true
                            elide: Text.ElideRight
                            text: Logic.clean(card.modelData.info.protocol)
                            font.weight: Theme.typography.weightBold
                        }
                        Chip {
                            text: card.modelData.state === "running" ? "Running"
                                : card.modelData.state === "not_running" ? "Not running" : "Incompatible version"
                            tone: card.modelData.state === "running" ? Theme.palette.success : Theme.palette.warning
                        }
                    }
                    LogosText {
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                        color: Theme.palette.textTertiary
                        font.pixelSize: 11
                        text: Logic.clean(card.modelData.module)
                    }
                    Repeater {
                        model: card.modelData.accounts
                        LogosText {
                            required property var modelData
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            font.pixelSize: Theme.typography.secondaryText
                            text: Logic.clean(modelData.address) + "  ·  " + root.accountState(modelData.state)
                        }
                    }
                    RowLayout {
                        LogosButton {
                            objectName: "openSettings"
                            text: "Open settings"
                            compact: true
                            onClicked: root.store.launch(card.modelData.info.settings_app)
                        }
                        LogosButton {
                            objectName: "disconnect"
                            text: "Disconnect"
                            compact: true
                            onClicked: root.disconnectRequested(card.modelData)
                        }
                    }
                }
            }
        }
    }
}
