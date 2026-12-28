import QtQuick
import QtQuick.Templates as T
import PluSystemMonitor

// Who uses the network, or every connection: one row each, drawn like the
// process list, under a header that sorts.
Item {
    id: root

    required property NetworkModel rows
    /// The picked owner, and the picked connection among its.
    property string selectedOwner
    property bool waiting: false
    property string problem

    signal ownerSelected(string key)

    readonly property bool connections: rows.connections
    readonly property var columnDefs: ({
        place: { title: qsTr("Where"), width: 190, align: Text.AlignLeft, sort: "place" },
        connections: { title: qsTr("Connections"), width: 112, align: Text.AlignRight, sort: "connections" },
        rtt: { title: qsTr("Latency"), width: 84, align: Text.AlignRight, sort: "rtt" },
        download: { title: qsTr("Download"), width: 112, align: Text.AlignRight, sort: "download" },
        upload: { title: qsTr("Upload"), width: 112, align: Text.AlignRight, sort: "upload" },
        received: { title: qsTr("Received"), width: 100, align: Text.AlignRight, sort: "received" },
        sent: { title: qsTr("Sent"), width: 100, align: Text.AlignRight, sort: "sent" }
    })
    readonly property var columns: {
        const all = connections ? ["place", "rtt", "download", "upload", "received", "sent"]
                                : ["connections", "download", "upload", "received", "sent"]
        // The name must stay readable; what's also in the inspector goes first.
        const drop = connections ? ["sent", "received", "rtt"] : ["connections", "sent", "received"]
        const total = keys => keys.reduce((sum, key) => sum + columnDefs[key].width, 0)
        let shown = all
        while (drop.length > 0 && width - 2 * sidePadding - total(shown) < 230) {
            const key = drop.shift()
            shown = shown.filter(k => k !== key)
        }
        return shown
    }
    readonly property real sidePadding: 16
    readonly property real nameWidth: Math.max(120, width - 2 * sidePadding - 4
                                               - columns.reduce((sum, key) => sum + columnDefs[key].width, 0))

    clip: true

    function cellText(row, key) {
        switch (key) {
        case "place": return row.placeName
        case "connections": return row.connections || ""
        case "rtt": return row.rtt < 0 ? "" : Format.latency(row.rtt)
        case "download": return Format.rate(row.download)
        case "upload": return Format.rate(row.upload)
        case "received": return row.received < 0 ? "—" : Format.bytes(row.received)
        case "sent": return row.sent < 0 ? "—" : Format.bytes(row.sent)
        }
        return ""
    }

    // Against the busiest row, but a trickle never fills the bar.
    function barFraction(row, key) {
        const floor = 64 * 1024
        if (key === "download")
            return Math.max(0, row.download) / Math.max(rows.maxDownload, floor)
        if (key === "upload")
            return Math.max(0, row.upload) / Math.max(rows.maxUpload, floor)
        return 0
    }

    function sortBy(key) {
        if (rows.sortKey === key) {
            rows.descending = !rows.descending
        } else {
            rows.descending = !["name", "place"].includes(key)
            rows.sortKey = key
        }
    }

    function symbolOf(kind) {
        switch (kind) {
        case "other": return "stacked_bar_chart"
        case "user": return "group"
        case "unknown": return "question_mark"
        default: return "terminal"
        }
    }

    component HeaderCell: Item {
        id: cell

        property string title
        property string sortKey
        property int align: Text.AlignLeft

        readonly property bool active: root.rows.sortKey === sortKey

        height: header.height

        Row {
            anchors.verticalCenter: parent.verticalCenter
            anchors.left: cell.align === Text.AlignLeft ? parent.left : undefined
            anchors.right: cell.align === Text.AlignRight ? parent.right : undefined
            anchors.rightMargin: 10
            layoutDirection: cell.align === Text.AlignRight ? Qt.RightToLeft : Qt.LeftToRight
            spacing: 4

            StyledText {
                width: Math.min(implicitWidth, cell.width - 28)
                text: cell.title
                elide: Text.ElideRight
                color: cell.active ? Appearance.colors.primary : Appearance.colors.onSurfaceVariant
                font.pixelSize: Appearance.fontSize.smaller
                font.weight: Font.DemiBold
            }
            MaterialSymbol {
                anchors.verticalCenter: parent.verticalCenter
                visible: cell.active
                text: root.rows.descending ? "arrow_downward" : "arrow_upward"
                color: Appearance.colors.primary
                iconSize: 16
                weight: 600
            }
        }

        HoverHandler {
            cursorShape: Qt.PointingHandCursor
        }
        TapHandler {
            onTapped: root.sortBy(cell.sortKey)
        }
    }

    Row {
        id: header

        x: root.sidePadding
        height: 36

        HeaderCell {
            width: root.nameWidth
            title: root.connections ? qsTr("Remote") : qsTr("App")
            sortKey: "name"
        }
        Repeater {
            model: root.columns

            HeaderCell {
                required property string modelData
                width: root.columnDefs[modelData].width
                title: root.columnDefs[modelData].title
                sortKey: root.columnDefs[modelData].sort
                align: root.columnDefs[modelData].align
            }
        }
    }

    Rectangle {
        anchors.top: header.bottom
        x: root.sidePadding / 2
        width: parent.width - root.sidePadding
        height: 1
        color: Appearance.colors.outlineVariant
    }

    ListView {
        id: list

        anchors.top: header.bottom
        anchors.topMargin: 6
        anchors.bottom: parent.bottom
        width: parent.width
        clip: true
        model: root.rows
        spacing: 2
        reuseItems: true
        boundsBehavior: Flickable.StopAtBounds

        T.ScrollBar.vertical: StyledScrollBar {}

        delegate: Item {
            id: row

            required property int index
            required property string key
            required property string kind
            required property string title
            required property string detail
            required property string icon
            required property string owner
            required property string placeName
            required property string protocol
            required property int connections
            required property real rtt
            required property real download
            required property real upload
            required property real received
            required property real sent

            readonly property bool selected: owner !== "" && owner === root.selectedOwner
            readonly property color foreground: selected ? Appearance.colors.onSecondaryContainer : Appearance.colors.onSurface

            width: list.width - 12
            height: 48

            Rectangle {
                anchors.fill: parent
                radius: Appearance.rounding.small
                color: row.selected ? Appearance.colors.secondaryContainer
                     : Qt.alpha(Appearance.colors.onSurface, hover.hovered ? 0.05 : 0)

                Behavior on color {
                    ElementMoveFastColor {}
                }
            }

            Row {
                x: root.sidePadding
                height: parent.height

                Item {
                    width: root.nameWidth
                    height: parent.height

                    AppIcon {
                        id: icon
                        anchors.verticalCenter: parent.verticalCenter
                        visible: !badge.visible
                        size: 28
                        source: row.icon
                        name: row.title
                    }
                    ShapeIcon {
                        id: badge
                        anchors.verticalCenter: parent.verticalCenter
                        visible: row.icon === ""
                        size: 28
                        iconSize: 16
                        shape: row.kind === "other" ? "pentagon" : "cookie9"
                        symbol: root.symbolOf(row.kind)
                        color: row.selected ? Appearance.colors.primary : Appearance.colors.secondaryContainer
                        iconColor: row.selected ? Appearance.colors.onPrimary : Appearance.colors.onSecondaryContainer
                    }
                    Column {
                        anchors.left: icon.right
                        anchors.leftMargin: 12
                        anchors.right: parent.right
                        anchors.rightMargin: 12
                        anchors.verticalCenter: parent.verticalCenter

                        Row {
                            width: parent.width
                            spacing: 8

                            StyledText {
                                id: nameText
                                width: Math.min(implicitWidth, parent.width - (tag.visible ? tag.width + 8 : 0))
                                text: row.title
                                color: row.foreground
                                font.pixelSize: Appearance.fontSize.smallie
                                font.weight: row.selected ? Font.DemiBold : Font.Medium
                                elide: Text.ElideRight
                            }
                            StyledText {
                                id: tag
                                anchors.baseline: nameText.baseline
                                visible: row.protocol !== ""
                                text: row.protocol
                                color: Appearance.colors.primary
                                font.pixelSize: Appearance.fontSize.smallest
                                font.weight: Font.DemiBold
                            }
                        }
                        StyledText {
                            width: parent.width
                            text: row.detail
                            color: Appearance.colors.onSurfaceVariant
                            font.pixelSize: Appearance.fontSize.smaller
                            elide: Text.ElideRight
                        }
                    }
                }

                Repeater {
                    model: root.columns

                    Item {
                        id: cell

                        required property string modelData
                        readonly property var def: root.columnDefs[modelData]
                        readonly property real fraction: Math.min(1, root.barFraction(row, modelData))

                        width: def.width
                        height: row.height

                        Rectangle {
                            visible: width >= 6
                            x: 8
                            anchors.verticalCenter: parent.verticalCenter
                            height: 28
                            width: (parent.width - 12) * cell.fraction
                            radius: Math.min(Appearance.rounding.verySmall, width / 2)
                            color: Qt.alpha(cell.modelData === "upload" ? Appearance.colors.swap : Appearance.colors.network, 0.24)

                            Behavior on width {
                                enabled: !Appearance.performanceMode
                                NumberAnimation { duration: 400; easing.type: Easing.BezierSpline; easing.bezierCurve: Appearance.curves.expressiveEffects }
                            }
                        }
                        StyledText {
                            anchors.fill: parent
                            anchors.leftMargin: cell.def.align === Text.AlignLeft ? 0 : 4
                            anchors.rightMargin: 10
                            verticalAlignment: Text.AlignVCenter
                            horizontalAlignment: cell.def.align
                            text: root.cellText(row, cell.modelData)
                            color: text === "—" ? Appearance.colors.onSurfaceVariant : row.foreground
                            font.pixelSize: Appearance.fontSize.smallie
                            tabularNumbers: true
                            elide: Text.ElideRight
                        }
                    }
                }
            }

            HoverHandler {
                id: hover
                cursorShape: Qt.PointingHandCursor
            }
            TapHandler {
                onTapped: root.ownerSelected(row.selected ? "" : row.owner)
            }
        }
    }

    LoadingState {
        anchors.centerIn: list
        visible: list.count === 0 && root.waiting
    }

    EmptyState {
        anchors.centerIn: list
        visible: list.count === 0 && !root.waiting
        symbol: root.problem ? "link_off" : root.rows.filter ? "search_off" : "lan"
        title: root.problem ? qsTr("Can't Look at Connections")
             : root.rows.filter ? qsTr("Nothing Matches") : qsTr("All Quiet")
        description: root.problem ? root.problem
                   : root.rows.filter ? qsTr("Nothing matches “%1”. Search for an app, a country, a network, an address or a port.").arg(root.rows.filter)
                                      : qsTr("Nothing uses the network right now.")
    }
}
