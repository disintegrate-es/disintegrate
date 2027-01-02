#[cfg(feature = "avro")]
pub mod avro;
#[cfg(feature = "json")]
pub mod json;

#[cfg(feature = "messagepack")]
pub mod messagepack;

#[cfg(feature = "prost")]
pub mod prost;
#[cfg(feature = "protobuf")]
pub mod protobuf;

/// Serialization and deserialization error.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// an error occurred during the serialization of the data
    #[error("serialization error: {0}")]
    Serialization(#[source] Box<dyn std::error::Error + Sync + Send>),
    /// an error occurred during the deserialization of the data
    #[error("deserialization error: {0}")]
    Deserialization(#[source] Box<dyn std::error::Error + Sync + Send>),
    /// an error occurred while converting the persisted data to the application data
    #[error("conversion error")]
    Conversion,
}

impl Error {
    /// Wraps the error of a serialization backend into [`Error::Serialization`].
    pub fn serialization<E: std::error::Error + Sync + Send + 'static>(err: E) -> Self {
        Self::Serialization(Box::new(err))
    }

    /// Wraps the error of a deserialization backend into [`Error::Deserialization`].
    pub fn deserialization<E: std::error::Error + Sync + Send + 'static>(err: E) -> Self {
        Self::Deserialization(Box::new(err))
    }
}

/// Defines the behavior for serializing values of type `T`.
pub trait Serializer<T> {
    /// Serializes a value of type `T` into a byte vector.
    ///
    /// # Arguments
    ///
    /// * `value` - The value to be serialized.
    ///
    /// # Returns
    ///
    /// A `Result` containing a byte vector with the serialized representation of the value
    /// on success, or an error on failure.
    fn serialize(&self, value: T) -> Result<Vec<u8>, Error>;
}

/// Defines the behavior for deserializing values of type `T`.
pub trait Deserializer<T> {
    /// Deserializes a byte vector into a value of type `T`.
    ///
    /// # Arguments
    ///
    /// * `data` - The byte vector to be deserialized.
    ///
    /// # Returns
    ///
    /// A `Result` containing the deserialized value on success, or an error on failure.
    fn deserialize(&self, data: Vec<u8>) -> Result<T, Error>;
}

/// Combines the `Serializer` and `Deserializer` traits for convenience.
pub trait Serde<T>: Serializer<T> + Deserializer<T> {}

impl<K, T> Serde<T> for K where K: Serializer<T> + Deserializer<T> {}
