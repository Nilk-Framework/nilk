//! SHA-256 and SHA-512, in one call or streamed.

use std::io;

use sha2::Digest;

/// The SHA-256 digest of `data`.
pub fn sha256(data: impl AsRef<[u8]>) -> [u8; 32] {
    sha2::Sha256::digest(data.as_ref()).into()
}

/// The SHA-512 digest of `data`.
pub fn sha512(data: impl AsRef<[u8]>) -> [u8; 64] {
    sha2::Sha512::digest(data.as_ref()).into()
}

macro_rules! hasher {
    ($name:ident, $inner:ty, $len:literal, $doc:literal) => {
        #[doc = $doc]
        ///
        /// Feed it with [`update`](Self::update), or as an [`io::Write`],
        /// which hashes a file without reading it all into memory:
        ///
        /// ```no_run
        #[doc = concat!("let mut hasher = nilk_crypto::", stringify!($name), "::new();")]
        /// let mut file = std::fs::File::open("photo.jpg")?;
        /// std::io::copy(&mut file, &mut hasher)?;
        /// let digest = hasher.finalize();
        /// # Ok::<(), std::io::Error>(())
        /// ```
        #[derive(Clone, Default)]
        pub struct $name($inner);

        impl $name {
            /// A hasher that has seen no data.
            pub fn new() -> Self {
                Self::default()
            }

            /// Adds `data` to what is hashed.
            pub fn update(&mut self, data: impl AsRef<[u8]>) -> &mut Self {
                Digest::update(&mut self.0, data.as_ref());
                self
            }

            /// The digest of everything added.
            pub fn finalize(self) -> [u8; $len] {
                self.0.finalize().into()
            }
        }

        impl io::Write for $name {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                Digest::update(&mut self.0, buf);
                Ok(buf.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($name), " { .. }"))
            }
        }
    };
}

hasher!(Sha256, sha2::Sha256, 32, "A streaming SHA-256 hasher.");
hasher!(Sha512, sha2::Sha512, 64, "A streaming SHA-512 hasher.");
