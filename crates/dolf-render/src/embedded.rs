//! The fonts that the program brings with it, in a private collection: Geist for the UI and
//! `JetBrains Mono` for the terminals. They need not be installed, and look the same everywhere.

use std::fmt;

use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteFactory5, IDWriteFontCollection, IDWriteInMemoryFontFileLoader,
};
use windows::core::{Error, IUnknown, Interface, Result};

use crate::gpu::hresult_bits;

/// The family of the UI.
pub(crate) const UI_FAMILY: &str = "Geist";
/// The family of the terminals.
pub(crate) const GRID_FAMILY: &str = "JetBrains Mono";

/// Geist 1.10 and `JetBrains Mono` 2.304, both variable and under the SIL Open Font License 1.1:
/// see the `LICENSE` of each in `assets/fonts`.
static FILES: [&[u8]; 3] = [
    include_bytes!("../assets/fonts/Geist.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf"),
];

/// The collection of the embedded fonts. What is made from it reads the files through a loader
/// that lives as long as this, so it must not outlive it.
///
/// Field order matters: the collection is released before its loader is unregistered.
pub(crate) struct EmbeddedFonts {
    collection: IDWriteFontCollection,
    _loader: LoaderRegistration,
}

impl fmt::Debug for EmbeddedFonts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EmbeddedFonts").finish_non_exhaustive()
    }
}

/// Unregisters the in-memory font file loader when dropped.
///
/// It is registered on the shared DirectWrite factory, which is one for the whole process.
struct LoaderRegistration {
    factory: IDWriteFactory5,
    loader: IDWriteInMemoryFontFileLoader,
}

impl Drop for LoaderRegistration {
    fn drop(&mut self) {
        // SAFETY: the loader was registered on this factory by `EmbeddedFonts::load` and is
        // unregistered exactly once, here.
        if let Err(err) = unsafe { self.factory.UnregisterFontFileLoader(&self.loader) } {
            tracing::debug!(
                hresult = hresult_bits(err.code()),
                "font loader unregistration failed"
            );
        }
    }
}

impl EmbeddedFonts {
    /// Loads the files into a collection of `factory`. `system` is any live object that does not
    /// reference the loader.
    pub(crate) fn load(
        factory: &IDWriteFactory,
        system: &IDWriteFontCollection,
    ) -> Result<EmbeddedFonts> {
        let factory: IDWriteFactory5 = factory.cast()?;
        // The data is `'static`, so it needs no owner to keep it alive; passing one anyway stops
        // DirectWrite from copying the fonts into private memory. The system collection does not
        // reference this loader, so no reference cycle is created.
        let owner: IUnknown = system.cast()?;
        // SAFETY: the loader is registered before use and unregistered by `LoaderRegistration`;
        // each file is `'static` and `size` is its exact length; every other call is a plain
        // factory or query call on live objects.
        unsafe {
            let loader = factory.CreateInMemoryFontFileLoader()?;
            factory.RegisterFontFileLoader(&loader)?;
            let registration = LoaderRegistration {
                factory: factory.clone(),
                loader: loader.clone(),
            };
            let builder = factory.CreateFontSetBuilder()?;
            for data in FILES {
                let size = u32::try_from(data.len()).map_err(|_| Error::from(E_INVALIDARG))?;
                let file = loader.CreateInMemoryFontFileReference(
                    &factory,
                    data.as_ptr().cast(),
                    size,
                    &owner,
                )?;
                builder.AddFontFile(&file)?;
            }
            let collection = factory.CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?;
            if collection.GetFontFamilyCount() == 0 {
                return Err(E_FAIL.into());
            }
            Ok(EmbeddedFonts {
                collection: collection.cast()?,
                _loader: registration,
            })
        }
    }

    pub(crate) fn collection(&self) -> &IDWriteFontCollection {
        &self.collection
    }
}
