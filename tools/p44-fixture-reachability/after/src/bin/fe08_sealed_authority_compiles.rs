//! FE-08 (positive control): the sealed store authority type and its resolver
//! stay nameable through the public API, so the fixture isolation did not
//! remove the legitimate authority surface.

use af_audit_runtime::durable::{VerifiedLocalStoreAuthority, resolve_local_store_authority};
use af_audit_runtime::durable::genesis::{GenesisError, GenesisRequest};

fn main() {
    let resolver: fn(&std::path::Path, &GenesisRequest) -> Result<VerifiedLocalStoreAuthority, GenesisError> =
        resolve_local_store_authority;
    let _ = resolver;
    println!("P44_FE08_SEALED_AUTHORITY_API_COMPILES");
}
