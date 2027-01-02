import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

// Which account a dialog starts something from. Out of sight when there is only one.
ColumnLayout {
    id: root

    required property var store
    // Only accounts that can make groups.
    property bool forGroups: false
    // Only accounts of this protocol, if set.
    property string protocol: ""
    property alias name: picker.objectName
    readonly property var accounts: store.adapters.reduce(function (all, a) {
        if (root.protocol !== "" && a.info.protocol !== root.protocol)
            return all
        return all.concat(a.accounts.filter(function (x) { return !root.forGroups || x.new_groups !== "none" }).map(function (x) {
            return { key: JSON.stringify([a.module, x.id]), label: Logic.accountLabel(a.accounts, x, a.info.protocol),
                     module: a.module, account: x.id, address: x.address, newGroups: x.new_groups, hint: Logic.clean(a.info.address_hint),
                     groupAddress: a.info.group_address, state: x.state, settings: a.info.settings_app }
        }))
    }, [])
    // The key of the chosen account. The picker's index means another one when accounts come and go.
    property string chosen: ""
    readonly property var from: accounts.find(function (a) { return a.key === chosen }) || null

    readonly property bool choice: accounts.length > 1 || accounts.length > 0 && !from

    // Starts with this account, or else the one used last.
    function begin(key) {
        var last = accounts.findIndex(function (a) { return a.key === (key || store.ui.from) })
        chosen = accounts.length ? accounts[Math.max(0, last)].key : ""
        picker.follow()
    }

    visible: choice
    spacing: Theme.spacing.small

    LogosText {
        text: "From"
        color: Theme.palette.textSecondary
        font.pixelSize: Theme.typography.secondaryText
    }
    LogosComboBox {
        id: picker
        Layout.fillWidth: true
        model: root.accounts
        function follow() {
            currentIndex = root.accounts.findIndex(function (a) { return a.key === root.chosen })
        }
        onModelChanged: follow()
        onActivated: function (index) { root.chosen = root.accounts[index].key }
        textRole: "label"
    }
}
