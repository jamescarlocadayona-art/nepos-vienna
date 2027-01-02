use argon2::{Algorithm, Argon2, Block, Params, Version};
use subtle::ConstantTimeEq;
use zeroize::Zeroize;

use super::accounts::SecurityError;

pub const PASSWORD_MIN_BYTES: usize = 12;
pub const PASSWORD_MAX_BYTES: usize = 128;
pub const ARGON2_BLOCKS: usize = Params::DEFAULT_M_COST as usize;
pub const ARGON2_WORKSPACE_BYTES: usize = ARGON2_BLOCKS * Block::SIZE;
const SALT_BYTES: usize = 16;
const DIGEST_BYTES: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntropyError {
    Unsupported,
    Unavailable,
}

/// A source whose implementation provides cryptographically secure random bytes.
///
/// # Safety
/// Implementors must not return predictable, reused, or partially initialized bytes as success.
pub unsafe trait SecureRandomSource {
    fn fill_bytes(&mut self, output: &mut [u8]) -> Result<(), EntropyError>;
}

/// x86 RDRAND provider. It has no deterministic fallback.
pub struct HardwareEntropy;

// SAFETY: Successful calls return values produced by the CPU RDRAND instruction.
unsafe impl SecureRandomSource for HardwareEntropy {
    fn fill_bytes(&mut self, output: &mut [u8]) -> Result<(), EntropyError> {
        #[cfg(target_arch = "x86_64")]
        {
            if !rdrand_supported() {
                output.zeroize();
                return Err(EntropyError::Unsupported);
            }
            for chunk in output.chunks_mut(core::mem::size_of::<u64>()) {
                let mut value = 0u64;
                let mut generated = false;
                for _ in 0..10 {
                    let success: u8;
                    // SAFETY: CPUID support is checked before executing RDRAND. The carry flag
                    // reports whether the instruction returned fresh random output.
                    unsafe {
                        core::arch::asm!(
                            "rdrand {value}",
                            "setc {success}",
                            value = inout(reg) value,
                            success = out(reg_byte) success,
                            options(nomem, nostack)
                        );
                    }
                    if success != 0 {
                        generated = true;
                        break;
                    }
                    core::hint::spin_loop();
                }
                if !generated {
                    output.zeroize();
                    return Err(EntropyError::Unavailable);
                }
                let mut bytes = value.to_le_bytes();
                chunk.copy_from_slice(&bytes[..chunk.len()]);
                bytes.zeroize();
                value.zeroize();
            }
            Ok(())
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            output.zeroize();
            Err(EntropyError::Unsupported)
        }
    }
}

#[cfg(target_arch = "x86_64")]
fn rdrand_supported() -> bool {
    let maximum = core::arch::x86_64::__cpuid(0).eax;
    maximum >= 1 && (core::arch::x86_64::__cpuid(1).ecx & (1 << 30)) != 0
}

pub struct PasswordBuffer {
    bytes: [u8; PASSWORD_MAX_BYTES],
    length: usize,
}

impl PasswordBuffer {
    pub const fn new() -> Self {
        Self {
            bytes: [0; PASSWORD_MAX_BYTES],
            length: 0,
        }
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > PASSWORD_MAX_BYTES
            || bytes.iter().any(|byte| !(0x20..=0x7e).contains(byte))
        {
            return None;
        }
        let mut buffer = Self::new();
        buffer.bytes[..bytes.len()].copy_from_slice(bytes);
        buffer.length = bytes.len();
        Some(buffer)
    }

    pub fn push(&mut self, byte: u8) -> bool {
        if !(0x20..=0x7e).contains(&byte) || self.length == self.bytes.len() {
            return false;
        }
        self.bytes[self.length] = byte;
        self.length += 1;
        true
    }

    pub fn pop(&mut self) -> bool {
        if self.length == 0 {
            return false;
        }
        self.length -= 1;
        self.bytes[self.length].zeroize();
        true
    }

    pub fn clear(&mut self) {
        self.bytes.zeroize();
        self.length = 0;
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.length]
    }

    pub fn len(&self) -> usize {
        self.length
    }

    pub fn is_empty(&self) -> bool {
        self.length == 0
    }
}

impl Default for PasswordBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl core::fmt::Debug for PasswordBuffer {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str("PasswordBuffer([REDACTED])")
    }
}

impl Drop for PasswordBuffer {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Caller-owned Argon2 scratch space, cleared after each derivation and when dropped.
pub struct CredentialWorkspace<'a> {
    blocks: &'a mut [Block],
}

impl<'a> CredentialWorkspace<'a> {
    /// Requires at least [`ARGON2_BLOCKS`] blocks (19 MiB at the default parameters).
    pub fn new(blocks: &'a mut [Block]) -> Result<Self, SecurityError> {
        if blocks.len() < ARGON2_BLOCKS {
            return Err(SecurityError::WorkspaceTooSmall);
        }
        blocks.iter_mut().zeroize();
        Ok(Self { blocks })
    }
}

impl Drop for CredentialWorkspace<'_> {
    fn drop(&mut self) {
        self.blocks.iter_mut().zeroize();
    }
}

pub(super) struct CredentialVerifier {
    salt: [u8; SALT_BYTES],
    digest: [u8; DIGEST_BYTES],
}

impl CredentialVerifier {
    pub(super) fn from_persistent_parts(
        salt: [u8; SALT_BYTES],
        digest: [u8; DIGEST_BYTES],
    ) -> Self {
        Self { salt, digest }
    }

    pub(super) fn persistent_parts(&self) -> (&[u8; SALT_BYTES], &[u8; DIGEST_BYTES]) {
        (&self.salt, &self.digest)
    }

    pub(super) fn create(
        password: &[u8],
        random: &mut impl SecureRandomSource,
        workspace: &mut CredentialWorkspace<'_>,
    ) -> Result<Self, SecurityError> {
        validate_password(password)?;
        let mut salt = [0; SALT_BYTES];
        if random.fill_bytes(&mut salt).is_err() {
            salt.zeroize();
            return Err(SecurityError::EntropyUnavailable);
        }
        let mut digest = [0; DIGEST_BYTES];
        if derive(password, &salt, &mut digest, workspace).is_err() {
            salt.zeroize();
            digest.zeroize();
            return Err(SecurityError::CredentialEngineFailure);
        }
        Ok(Self { salt, digest })
    }

    pub(super) fn verify(
        &self,
        password: &[u8],
        workspace: &mut CredentialWorkspace<'_>,
    ) -> Result<bool, SecurityError> {
        if password.len() > PASSWORD_MAX_BYTES {
            return Ok(false);
        }
        let mut actual = [0; DIGEST_BYTES];
        let derived = derive(password, &self.salt, &mut actual, workspace);
        let matches = derived.is_ok() && bool::from(actual.ct_eq(&self.digest));
        actual.zeroize();
        if derived.is_err() {
            return Err(SecurityError::CredentialEngineFailure);
        }
        Ok(matches)
    }
}

impl Drop for CredentialVerifier {
    fn drop(&mut self) {
        self.salt.zeroize();
        self.digest.zeroize();
    }
}

fn validate_password(password: &[u8]) -> Result<(), SecurityError> {
    if !(PASSWORD_MIN_BYTES..=PASSWORD_MAX_BYTES).contains(&password.len())
        || password.iter().any(|byte| !(0x20..=0x7e).contains(byte))
    {
        return Err(SecurityError::InvalidPassword);
    }
    Ok(())
}

fn derive(
    password: &[u8],
    salt: &[u8; SALT_BYTES],
    output: &mut [u8; DIGEST_BYTES],
    workspace: &mut CredentialWorkspace<'_>,
) -> Result<(), argon2::Error> {
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::default());
    let blocks = &mut workspace.blocks[..ARGON2_BLOCKS];
    let result = argon2.hash_password_into_with_memory(password, salt, output, &mut *blocks);
    blocks.iter_mut().zeroize();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestEntropy(u8);

    // SAFETY: This deterministic implementation is confined to tests and never used in a kernel.
    unsafe impl SecureRandomSource for TestEntropy {
        fn fill_bytes(&mut self, output: &mut [u8]) -> Result<(), EntropyError> {
            for byte in output {
                self.0 = self.0.wrapping_add(1);
                *byte = self.0;
            }
            Ok(())
        }
    }

    #[test]
    fn password_buffer_is_bounded_and_redacts_debug_output() {
        let mut password = PasswordBuffer::new();
        assert!(password.push(b'a'));
        assert!(!password.push(b'\n'));
        assert_eq!(password.as_bytes(), b"a");
        assert_eq!(std::format!("{password:?}"), "PasswordBuffer([REDACTED])");
        assert!(password.pop());
        assert!(password.is_empty());
    }

    #[test]
    fn refuses_a_workspace_below_the_argon2id_memory_cost() {
        let mut too_small = [];
        assert_eq!(
            CredentialWorkspace::new(&mut too_small).err(),
            Some(SecurityError::WorkspaceTooSmall)
        );
    }

    #[test]
    fn argon2id_verifier_uses_salt_and_clears_working_memory() {
        let mut blocks = vec![Block::new(); ARGON2_BLOCKS];
        let mut workspace = CredentialWorkspace::new(&mut blocks).unwrap();
        let mut entropy = TestEntropy(0);
        let verifier =
            CredentialVerifier::create(b"correct horse battery", &mut entropy, &mut workspace)
                .unwrap();
        assert!(verifier
            .verify(b"correct horse battery", &mut workspace)
            .unwrap());
        assert!(!verifier
            .verify(b"incorrect password", &mut workspace)
            .unwrap());
    }
}
