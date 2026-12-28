import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import PluSystemMonitor

// The inspector for the picked app or place: how much it moves, how it went
// lately, and each of its connections.
Rectangle {
    id: root

    required property Monitor monitor
    property string owner
    property string place
    property var details: null

    signal closeRequested()
    signal processRequested(int pid)

    readonly property bool chosen: owner !== "" || place !== ""

    function reload() {
        const json = visible && chosen ? monitor.networkDetails(owner, place) : ""
        details = json ? JSON.parse(json) : null
    }

    onOwnerChanged: reload()
    onPlaceChanged: reload()
    onVisibleChanged: reload()

    radius: Appearance.rounding.large
    color: Appearance.colors.layer1
    clip: true

    Connections {
        target: root.monitor
        function onNetworkUpdated() {
            root.reload()
            connections.refresh()
        }
        function onAssetsChanged() { root.reload() }
    }

    NetworkModel {
        id: connections

        monitor: root.monitor
        active: root.visible && root.chosen
        connections: true
        sortKey: "received"
        owner: root.owner
        place: root.place
    }

    // See ProcessDetails.Stat for why the preferred width is pinned.
    component Stat: Column {
        property string label
        property string value
        property color valueColor: Appearance.colors.onSurface

        Layout.fillWidth: true
        Layout.preferredWidth: 1
        spacing: 2

        StyledText {
            text: parent.label
            color: Appearance.colors.onSurfaceVariant
            font.pixelSize: Appearance.fontSize.smaller
        }
        StyledText {
            width: parent.width
            text: parent.value
            color: parent.valueColor
            font.weight: Font.DemiBold
            tabularNumbers: true
            elide: Text.ElideRight
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 20
        spacing: 16

        RowLayout {
            Layout.fillWidth: true
            spacing: 12

            AppIcon {
                Layout.alignment: Qt.AlignTop
                visible: root.details !== null && !!root.details.icon
                size: 40
                source: root.details?.icon ?? ""
                name: root.details?.title ?? ""
            }
            ShapeIcon {
                Layout.alignment: Qt.AlignTop
                visible: !root.details || !root.details.icon
                size: 40
                iconSize: 21
                shape: !root.details ? "ghostish" : root.details.kind === "place" ? "cookie7" : "cookie9"
                symbol: !root.details ? "link_off" : root.details.kind === "place" ? "location_on"
                      : root.details.kind === "other" ? "stacked_bar_chart" : "terminal"
            }

            Column {
                Layout.fillWidth: true
                Layout.preferredWidth: 1
                spacing: 2

                TitleText {
                    width: parent.width
                    text: root.details?.title ?? qsTr("Nothing Left")
                    font.pixelSize: Appearance.fontSize.larger
                    elide: Text.ElideRight
                }
                StyledText {
                    width: parent.width
                    text: root.details?.detail ?? qsTr("Its connections are closed.")
                    color: Appearance.colors.onSurfaceVariant
                    font.pixelSize: Appearance.fontSize.smaller
                    wrapMode: Text.Wrap
                }
            }

            IconButton {
                Layout.alignment: Qt.AlignTop
                symbol: "close"
                size: 36
                iconSize: 20
                tooltip: qsTr("Close")
                onClicked: root.closeRequested()
            }
        }

        Item {
            id: graphs

            readonly property var download: root.details?.downloadHistory ?? []
            readonly property var upload: root.details?.uploadHistory ?? []
            // One scale for both, so they compare.
            readonly property real peak: Math.max(10240, ...download, ...upload) * 1.15

            Layout.fillWidth: true
            Layout.preferredHeight: 84
            visible: download.length > 1

            LiveGraph {
                anchors.fill: parent
                values: graphs.download
                maxValue: graphs.peak
                interval: root.monitor.intervalMs
                color: Appearance.colors.network
            }
            LiveGraph {
                anchors.fill: parent
                values: graphs.upload
                maxValue: graphs.peak
                interval: root.monitor.intervalMs
                color: Appearance.colors.swap
                showGrid: false
                fillOpacity: 0.5
            }
        }

        GridLayout {
            Layout.fillWidth: true
            visible: root.details !== null
            columns: 2
            columnSpacing: 16
            rowSpacing: 12

            Stat {
                label: qsTr("Download")
                value: root.details ? Format.speed(root.details.download) : ""
                valueColor: Appearance.colors.network
            }
            Stat {
                label: qsTr("Upload")
                value: root.details ? Format.speed(root.details.upload) : ""
                valueColor: Appearance.colors.swap
            }
            Stat {
                label: qsTr("Received")
                value: root.details ? Format.bytes(root.details.received) : ""
            }
            Stat {
                label: qsTr("Sent")
                value: root.details ? Format.bytes(root.details.sent) : ""
            }
            Stat {
                visible: root.details !== null && root.details.rtt !== null
                label: qsTr("Best Latency")
                value: root.details && root.details.rtt !== null ? Format.latency(root.details.rtt) : ""
            }
            Stat {
                visible: root.details !== null && root.owner !== "" && root.details.countries > 0
                label: qsTr("Countries")
                value: root.details?.countries ?? ""
            }
        }

        // What "Other traffic" is, as nothing else here could say.
        StyledText {
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            visible: root.details?.kind === "other"
            text: qsTr("Linux counts bytes per connection for TCP only. What the network card moved beyond that is here: QUIC (most video and Google sites), games, calls and other UDP, connections too short to be seen, and the packets' own headers.")
            color: Appearance.colors.onSurfaceVariant
            font.pixelSize: Appearance.fontSize.smallie
            wrapMode: Text.Wrap
        }

        SectionLabel {
            Layout.fillWidth: true
            visible: connections.count > 0
            inset: 0
            text: connections.count === 1 ? qsTr("1 Connection") : qsTr("%1 Connections").arg(connections.count)
        }

        ListView {
            id: list

            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            spacing: 2
            reuseItems: true
            boundsBehavior: Flickable.StopAtBounds
            model: connections

            T.ScrollBar.vertical: StyledScrollBar {}

            delegate: Rectangle {
                id: row

                required property string title
                required property string detail
                required property string placeName
                required property string protocol
                required property int pid
                required property real rtt
                required property real download
                required property real upload
                required property real received
                required property real sent

                width: list.width - 8
                height: 62
                radius: Appearance.rounding.small
                color: Qt.alpha(Appearance.colors.onSurface, hover.hovered ? 0.05 : 0)

                Column {
                    anchors.verticalCenter: parent.verticalCenter
                    x: 8
                    width: parent.width - 16
                    spacing: 1

                    Item {
                        width: parent.width
                        height: name.height

                        StyledText {
                            id: name
                            anchors.left: parent.left
                            anchors.right: totals.left
                            anchors.rightMargin: 8
                            text: row.title
                            font.pixelSize: Appearance.fontSize.smallie
                            font.weight: Font.Medium
                            elide: Text.ElideRight
                        }
                        StyledText {
                            id: totals
                            anchors.right: parent.right
                            text: row.received < 0 ? "" : "↓ " + Format.bytes(row.received) + "  ↑ " + Format.bytes(row.sent)
                            color: row.download > 0 || row.upload > 0 ? Appearance.colors.network : Appearance.colors.onSurfaceVariant
                            font.pixelSize: Appearance.fontSize.smaller
                            tabularNumbers: true
                        }
                    }
                    StyledText {
                        width: parent.width
                        text: row.placeName + (row.rtt >= 0 ? " · " + Format.latency(row.rtt) : "")
                        color: Appearance.colors.onSurfaceVariant
                        font.pixelSize: Appearance.fontSize.smaller
                        elide: Text.ElideRight
                    }
                    StyledText {
                        width: parent.width
                        text: row.protocol + " · " + row.detail
                        color: Appearance.colors.onSurfaceVariant
                        opacity: 0.75
                        font.pixelSize: Appearance.fontSize.smaller
                        elide: Text.ElideMiddle
                    }
                }

                HoverHandler {
                    id: hover
                    cursorShape: row.pid >= 0 ? Qt.PointingHandCursor : undefined
                }
                TapHandler {
                    enabled: row.pid >= 0
                    onTapped: root.processRequested(row.pid)
                }
                Loader {
                    anchors.fill: parent
                    active: hover.hovered && row.pid >= 0
                    sourceComponent: StyledToolTip {
                        visible: true
                        text: qsTr("Show PID %1 in Processes").arg(row.pid)
                    }
                }
            }
        }
    }
}
