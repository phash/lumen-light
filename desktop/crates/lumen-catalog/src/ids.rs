//! Kennungen des Katalogs. Zeilen-Ids kommen aus `AUTOINCREMENT` und werden
//! nie wiederverwendet (A66); `JobId` zaehlt der Katalog im Speicher.

use serde::Serialize;

macro_rules! id_typ {
    ($(#[$doc:meta] $name:ident($inner:ty);)*) => {
        $(
            #[$doc]
            #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
            #[serde(transparent)]
            pub struct $name(pub $inner);
        )*
    };
}

id_typ! {
    /// Zeile in `images`.
    ImageId(i64);
    /// Zeile in `folders`.
    FolderId(i64);
    /// Zeile in `volumes`.
    VolumeId(i64);
    /// Zeile in `imports`.
    ImportId(i64);
    /// Hintergrundauftrag (Import, Hash, Vorschaubilder), nur im Speicher.
    JobId(u64);
}
