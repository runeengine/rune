//! Archives in Cloudflare R2.

use registry_core::{BlobKey, BlobStore};
use std::io;
use worker::Bucket;
use worker::send::SendFuture;

/// [`BlobStore`] in an R2 bucket, by key.
pub struct R2BlobStore {
    bucket: Bucket,
}

impl R2BlobStore {
    pub fn new(bucket: Bucket) -> Self {
        Self { bucket }
    }
}

impl BlobStore for R2BlobStore {
    fn put(&self, key: &BlobKey, data: Vec<u8>) -> impl Future<Output = io::Result<()>> + Send {
        SendFuture::new(async move {
            let put = self.bucket.put(key.as_str(), data).execute().await;
            put.map_err(io::Error::other)?;
            Ok(())
        })
    }

    fn get(&self, key: &BlobKey) -> impl Future<Output = io::Result<Option<Vec<u8>>>> + Send {
        SendFuture::new(async move {
            let object = self.bucket.get(key.as_str()).execute().await;
            let object = object.map_err(io::Error::other)?;
            let Some(body) = object.as_ref().and_then(|object| object.body()) else {
                return Ok(None);
            };
            body.bytes().await.map(Some).map_err(io::Error::other)
        })
    }

    fn delete(&self, key: &BlobKey) -> impl Future<Output = io::Result<()>> + Send {
        SendFuture::new(async move {
            let deleted = self.bucket.delete(key.as_str()).await;
            deleted.map_err(io::Error::other)
        })
    }
}
