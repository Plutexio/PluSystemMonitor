import QtQuick
import PluSystemMonitor

// Where this machine is on the map, and the city database.
StyledPopover {
    id: root

    property var home: null

    signal chooseHomeRequested()
    signal resetHomeRequested()

    title: qsTr("Map")
    symbol: "public"
    iconShape: "cookie9"
    width: 330

    contentItem: Column {
        id: body

        spacing: 10

        SectionLabel {
            width: body.width
            inset: 0
            text: qsTr("This Machine")
        }
        StyledText {
            width: body.width
            text: !root.home ? qsTr("Nobody knows where it is, so no lines are drawn.")
                : root.home.chosen ? qsTr("Where you put it.")
                : qsTr("Near %1, going by its time zone or address.").arg(root.home.name)
            color: Appearance.colors.onSurfaceVariant
            font.pixelSize: Appearance.fontSize.smallie
            wrapMode: Text.Wrap
        }
        Row {
            spacing: 8

            TextButton {
                variant: TextButton.Tonal
                symbol: "add_location_alt"
                text: qsTr("Choose on Map")
                onClicked: {
                    root.close()
                    root.chooseHomeRequested()
                }
            }
            TextButton {
                visible: root.home !== null && root.home.chosen === true
                variant: TextButton.Text
                text: qsTr("Reset")
                onClicked: root.resetHomeRequested()
            }
        }

        SectionLabel {
            width: body.width
            inset: 0
            text: qsTr("Cities")
        }
        StyledText {
            width: body.width
            text: Geography.downloading ? qsTr("Downloading… %1 MB of about 60").arg(Geography.downloaded)
                : Geography.hasCities ? qsTr("Places are shown by city. Everything is looked up on this computer.")
                : qsTr("Places are shown by country. With DB-IP's free database (60 MB download, 125 MB on disk) they're shown by city. No address ever leaves this computer.")
            color: Appearance.colors.onSurfaceVariant
            font.pixelSize: Appearance.fontSize.smallie
            wrapMode: Text.Wrap
        }
        Row {
            spacing: 8

            TextButton {
                variant: TextButton.Tonal
                symbol: Geography.downloading ? "close" : Geography.hasCities ? "refresh" : "download"
                text: Geography.downloading ? qsTr("Cancel") : Geography.hasCities ? qsTr("Update") : qsTr("Download Cities")
                onClicked: Geography.downloading ? Geography.cancelDownload() : Geography.downloadCities()
            }
            TextButton {
                visible: Geography.hasCities && !Geography.downloading
                variant: TextButton.Text
                text: qsTr("Remove")
                onClicked: Geography.removeCities()
            }
        }
        StyledText {
            width: body.width
            text: qsTr("Map: Natural Earth. Addresses: geo-whois-asn-country, IPtoASN") + (Geography.hasCities ? ". <a href='https://db-ip.com'>IP Geolocation by DB-IP</a>" : "")
            textFormat: Text.StyledText
            color: Appearance.colors.onSurfaceVariant
            font.pixelSize: Appearance.fontSize.smallest
            wrapMode: Text.Wrap
            onLinkActivated: link => Qt.openUrlExternally(link)
        }
    }
}
