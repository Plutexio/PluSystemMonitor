//! The `Geography` QML singleton: the world map, and the city database that
//! makes it precise (see `geo` and `city_db`).

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qpointf.h");
        type QPointF = cxx_qt_lib::QPointF;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        /// Addresses are placed by city rather than by country.
        #[qproperty(bool, has_cities, cxx_name = "hasCities")]
        #[qproperty(bool, downloading)]
        /// Megabytes downloaded so far.
        #[qproperty(i32, downloaded)]
        type Geography = super::GeographyRust;

        /// `{ width, height, countries: [{ code, name, path, x, y }] }`, the
        /// paths as SVG in the map's units.
        #[qinvokable]
        fn world(&self) -> QString;

        /// Unpacks what lookups need ahead of the first one, in the background.
        #[qinvokable]
        fn prepare(self: Pin<&mut Self>);

        /// Downloads the city database (some 60 MB from db-ip.com).
        #[qinvokable]
        fn download_cities(self: Pin<&mut Self>);

        #[qinvokable]
        fn cancel_download(self: Pin<&mut Self>);

        #[qinvokable]
        fn remove_cities(self: Pin<&mut Self>);

        /// A point on the map as (longitude, latitude).
        #[qinvokable]
        fn degrees_at(&self, x: f64, y: f64) -> QPointF;

        /// Degrees to a point on the map.
        #[qinvokable]
        fn point_at(&self, latitude: f64, longitude: f64) -> QPointF;

        /// Addresses may be somewhere else now: `Monitor.relocateNetwork()`.
        #[qsignal]
        fn places_changed(self: Pin<&mut Self>);

        #[qsignal]
        fn failed(self: Pin<&mut Self>, message: &QString);
    }

    impl cxx_qt::Threading for Geography {}
}

use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QPointF, QString};

use crate::{city_db, geo};

#[derive(Default)]
pub struct GeographyRust {
    has_cities: bool,
    downloading: bool,
    downloaded: i32,
    cancel: Arc<AtomicBool>,
}

impl Drop for GeographyRust {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl qobject::Geography {
    pub fn world(&self) -> QString {
        QString::from(geo::world_json())
    }

    pub fn prepare(self: Pin<&mut Self>) {
        let qt_thread = self.qt_thread();
        std::thread::spawn(move || {
            let has_cities = geo::shared().has_cities();
            let _ = qt_thread.queue(move |geography| geography.set_has_cities(has_cities));
        });
    }

    pub fn download_cities(mut self: Pin<&mut Self>) {
        if *self.downloading() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.as_mut().rust_mut().cancel = cancel.clone();
        self.as_mut().set_downloaded(0);
        self.as_mut().set_downloading(true);
        let qt_thread = self.qt_thread();
        std::thread::spawn(move || {
            let result = city_db::download(&cancel, |bytes| {
                let megabytes = (bytes / 1_000_000) as i32;
                let _ = qt_thread.queue(move |geography| geography.set_downloaded(megabytes));
            });
            let error = match result {
                Ok(cities) => {
                    geo::shared().set_cities(Some(cities));
                    None
                }
                Err(e) => Some(format!("{e:#}")),
            };
            let cancelled = cancel.load(Ordering::Relaxed);
            let _ = qt_thread.queue(move |mut geography| {
                geography.as_mut().set_downloading(false);
                match error {
                    None => {
                        geography.as_mut().set_has_cities(true);
                        geography.places_changed();
                    }
                    Some(_) if cancelled => {}
                    Some(error) => {
                        let message = format!("Could not download the city database: {error}");
                        geography.failed(&QString::from(&message));
                    }
                }
            });
        });
    }

    pub fn cancel_download(self: Pin<&mut Self>) {
        self.rust().cancel.store(true, Ordering::Relaxed);
    }

    pub fn remove_cities(mut self: Pin<&mut Self>) {
        if let Err(e) = city_db::remove() {
            let message = format!("Could not remove the city database: {e:#}");
            self.failed(&QString::from(&message));
            return;
        }
        geo::shared().set_cities(None);
        self.as_mut().set_has_cities(false);
        self.places_changed();
    }

    pub fn degrees_at(&self, x: f64, y: f64) -> QPointF {
        let (latitude, longitude) = geo::unproject(x, y);
        QPointF::new(longitude, latitude)
    }

    pub fn point_at(&self, latitude: f64, longitude: f64) -> QPointF {
        let (x, y) = geo::project(latitude, longitude);
        QPointF::new(x, y)
    }
}
