//! iCloud on the Mac, the iPhone and the iPad: the key-value store for the sealed shelves
//! (NSUbiquitousKeyValueStore) and the keychain for their keys.
//!
//! Both need the app to be signed for them. A copy that isn't (one built without the developer
//! account, or a test build) finds that out in [`platform`] and never touches either.
#![allow(non_upper_case_globals)] // Apple's names.

use std::collections::BTreeMap;
#[cfg(target_os = "macos")]
use std::ffi::{c_char, c_void};
use std::ptr::NonNull;
use std::sync::Mutex;

use block2::RcBlock;
use core_foundation::array::CFArray;
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::data::CFData;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::{CFString, CFStringRef};
use objc2::rc::autoreleasepool;
use objc2_foundation::{
    NSArray, NSData, NSFileManager, NSNotification, NSNotificationCenter, NSNumber, NSString, NSUbiquitousKeyValueStore,
    NSUbiquitousKeyValueStoreAccountChange, NSUbiquitousKeyValueStoreChangeReasonKey, NSUbiquitousKeyValueStoreChangedKeysKey,
    NSUbiquitousKeyValueStoreDidChangeExternallyNotification,
};
use security_framework_sys::access_control::{
    kSecAttrAccessibleAfterFirstUnlock, kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
};
use security_framework_sys::base::{errSecDuplicateItem, errSecItemNotFound, errSecSuccess};
use security_framework_sys::item::*;
use security_framework_sys::keychain_item::{SecItemAdd, SecItemCopyMatching, SecItemDelete};

use super::seal::CloudKey;
use super::store::{Cloud, KeyRing};
use super::Platform;

pub(super) fn platform() -> Option<Platform> {
    data_protection()?;
    let ring = Keychain { group: shared_group()?, kept: Mutex::default() };
    Some(Platform { cloud: Box::new(KeyValueStore), ring: Box::new(ring) })
}

/// `kSecUseDataProtectionKeychain`, which asks for the keychain with the groups. A Mac has it since
/// macOS 10.15 and is asked for it by name: one that is older would not even start an app that is
/// linked to it, and goes without iCloud sync instead.
#[cfg(target_os = "macos")]
fn data_protection() -> Option<CFString> {
    extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
    const RTLD_DEFAULT: isize = -2;
    let constant = unsafe { dlsym(RTLD_DEFAULT as *mut c_void, c"kSecUseDataProtectionKeychain".as_ptr()) };
    NonNull::new(constant.cast::<CFStringRef>()).map(|constant| name(unsafe { constant.read() }))
}

#[cfg(target_os = "ios")]
fn data_protection() -> Option<CFString> {
    Some(name(unsafe { kSecUseDataProtectionKeychain }))
}

/// The keychain group Waft's apps share, if this copy is signed for it and for iCloud.
#[cfg(target_os = "macos")]
fn shared_group() -> Option<String> {
    entitlement("com.apple.developer.ubiquity-kvstore-identifier")?;
    let groups = entitlement("keychain-access-groups")?.downcast_into::<CFArray>()?;
    let groups = groups.iter().map(|group| unsafe { CFString::wrap_under_get_rule(*group as CFStringRef) }.to_string());
    groups.into_iter().find(|group| group.contains(".app.waftmail.sync"))
}

#[cfg(target_os = "macos")]
fn entitlement(name: &str) -> Option<CFType> {
    #[link(name = "Security", kind = "framework")]
    extern "C" {
        fn SecTaskCreateFromSelf(allocator: CFTypeRef) -> CFTypeRef;
        fn SecTaskCopyValueForEntitlement(task: CFTypeRef, name: CFStringRef, error: *mut CFTypeRef) -> CFTypeRef;
    }
    unsafe {
        let task = NonNull::new(SecTaskCreateFromSelf(std::ptr::null()).cast_mut())?;
        let task = CFType::wrap_under_create_rule(task.as_ptr());
        let name = CFString::new(name);
        let value = SecTaskCopyValueForEntitlement(task.as_CFTypeRef(), name.as_concrete_TypeRef(), std::ptr::null_mut());
        (!value.is_null()).then(|| CFType::wrap_under_create_rule(value))
    }
}

/// An iPhone app can't ask for its own entitlements; its Info.plist names the group.
#[cfg(target_os = "ios")]
fn shared_group() -> Option<String> {
    use objc2_foundation::NSBundle;
    let value = NSBundle::mainBundle().objectForInfoDictionaryKey(&NSString::from_str("WaftICloudGroup"))?;
    let group = value.downcast::<NSString>().ok()?.to_string();
    // Without a team to sign for, the build leaves the prefix out.
    (group.find(".app.waftmail.sync")? > 0).then_some(group)
}

/// What the reader calls this device.
pub(super) fn device_name() -> String {
    #[cfg(target_os = "macos")]
    {
        use system_configuration::sys::dynamic_store_copy_specific::SCDynamicStoreCopyComputerName;
        let name = unsafe { SCDynamicStoreCopyComputerName(std::ptr::null(), std::ptr::null_mut()) };
        if name.is_null() { "Mac".into() } else { unsafe { CFString::wrap_under_create_rule(name) }.to_string() }
    }
    // The phone app says it itself (`Core::set_icloud_device`).
    #[cfg(not(target_os = "macos"))]
    "iPhone".into()
}

struct KeyValueStore;

/// When a device last asked for what is new.
const ASKED: &str = "v1.asked";

fn store() -> objc2::rc::Retained<NSUbiquitousKeyValueStore> {
    NSUbiquitousKeyValueStore::defaultStore()
}

impl Cloud for KeyValueStore {
    fn signed_in(&self) -> bool {
        autoreleasepool(|_| NSFileManager::defaultManager().ubiquityIdentityToken().is_some())
    }

    fn read(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        autoreleasepool(|_| {
            let store = store();
            let names = store.dictionaryRepresentation().allKeys();
            let ours = names.iter().filter(|name| name.to_string().starts_with("v1."));
            Ok(ours.filter_map(|name| Some((name.to_string(), store.dataForKey(&name)?.to_vec()))).collect())
        })
    }

    fn write(&self, name: &str, value: Option<&[u8]>) -> Result<(), String> {
        autoreleasepool(|_| {
            let name = NSString::from_str(name);
            match value {
                Some(value) => store().setData_forKey(Some(&NSData::with_bytes(value)), &name),
                None => store().removeObjectForKey(&name),
            }
        });
        Ok(())
    }

    fn exchange(&self) {
        autoreleasepool(|_| store().synchronize());
    }

    fn fetch(&self) {
        // Only to deliver something new does the system turn to iCloud at once, and then it also
        // brings what is new there. `synchronize` alone, or an old value, doesn't make it.
        let _ = self.write(ASKED, Some(super::now().to_string().as_bytes()));
        self.exchange();
    }

    fn watch(&self, changed: Box<dyn Fn(bool) + Send + Sync>) {
        let block = RcBlock::new(move |notification: NonNull<NSNotification>| {
            let info = unsafe { notification.as_ref() }.userInfo();
            let about = |key: &NSString| info.as_ref()?.objectForKey(key.as_ref());
            let reason = about(unsafe { NSUbiquitousKeyValueStoreChangeReasonKey }).and_then(|reason| reason.downcast::<NSNumber>().ok());
            let another_account = reason.is_some_and(|reason| reason.integerValue() == NSUbiquitousKeyValueStoreAccountChange as isize);
            let names = about(unsafe { NSUbiquitousKeyValueStoreChangedKeysKey }).and_then(|names| names.downcast::<NSArray>().ok());
            let only_asked = names.is_some_and(|names| {
                names.len() == 1 && names.iter().all(|name| name.downcast::<NSString>().is_ok_and(|name| name.to_string() == ASKED))
            });
            if another_account || !only_asked {
                changed(another_account);
            }
        });
        let center = NSNotificationCenter::defaultCenter();
        let name = unsafe { NSUbiquitousKeyValueStoreDidChangeExternallyNotification };
        let watching = unsafe { center.addObserverForName_object_queue_usingBlock(Some(name), Some(store().as_ref()), None, &block) };
        // For the rest of the process.
        std::mem::forget(watching);
    }
}

#[link(name = "Security", kind = "framework")]
extern "C" {
    static kSecAttrAccessible: CFStringRef;
}

/// The keys, one item each: `service` "Waft iCloud", the key's id as the account. iCloud Keychain
/// carries the synchronizable ones; beside each lies a copy that stays on this device.
struct Keychain {
    group: String,
    /// The ids of the keys that are known to be in both places.
    kept: Mutex<Vec<String>>,
}

const SERVICE: &str = "Waft iCloud";

type Query = Vec<(CFString, CFType)>;

fn name(name: CFStringRef) -> CFString {
    unsafe { CFString::wrap_under_get_rule(name) }
}

fn failed(status: i32) -> String {
    format!("无法使用 iCloud 钥匙串（{status}）")
}

impl Keychain {
    fn query(&self, everywhere: bool) -> Query {
        let mut query = unsafe {
            vec![
                (name(kSecClass), name(kSecClassGenericPassword).into_CFType()),
                (name(kSecAttrService), CFString::new(SERVICE).into_CFType()),
                (name(kSecAttrAccessGroup), CFString::new(&self.group).into_CFType()),
                (name(kSecAttrSynchronizable), CFBoolean::from(everywhere).into_CFType()),
            ]
        };
        query.extend(data_protection().map(|key| (key, CFBoolean::true_value().into_CFType())));
        query
    }

    fn find(query: &Query) -> Result<Option<CFType>, String> {
        let query = CFDictionary::from_CFType_pairs(query);
        let mut found: CFTypeRef = std::ptr::null();
        match unsafe { SecItemCopyMatching(query.as_concrete_TypeRef(), &mut found) } {
            errSecSuccess if !found.is_null() => Ok(Some(unsafe { CFType::wrap_under_create_rule(found) })),
            errSecSuccess | errSecItemNotFound => Ok(None),
            status => Err(failed(status)),
        }
    }

    fn list(&self, everywhere: bool) -> Result<Vec<CloudKey>, String> {
        let mut all = self.query(everywhere);
        unsafe {
            all.push((name(kSecMatchLimit), name(kSecMatchLimitAll).into_CFType()));
            all.push((name(kSecReturnAttributes), CFBoolean::true_value().into_CFType()));
        }
        let Some(items) = Self::find(&all)?.and_then(|items| items.downcast_into::<CFArray>()) else { return Ok(Vec::new()) };
        let mut keys = Vec::new();
        for item in items.iter() {
            let item: CFDictionary = unsafe { CFDictionary::wrap_under_get_rule((*item).cast()) };
            let Some(id) = item.find(unsafe { kSecAttrAccount }.cast::<std::ffi::c_void>()) else { continue };
            let mut one = self.query(everywhere);
            unsafe {
                one.push((name(kSecAttrAccount), CFType::wrap_under_get_rule(*id)));
                one.push((name(kSecReturnData), CFBoolean::true_value().into_CFType()));
            }
            let bytes = Self::find(&one)?.and_then(|bytes| bytes.downcast_into::<CFData>());
            keys.extend(bytes.and_then(|bytes| CloudKey::from_bytes(bytes.bytes())));
        }
        Ok(keys)
    }

    fn add(&self, key: &CloudKey, everywhere: bool) -> Result<(), String> {
        let mut item = self.query(everywhere);
        unsafe {
            // Readable while the device is locked, once it was unlocked after a start: mail is
            // fetched then too.
            let when = if everywhere { kSecAttrAccessibleAfterFirstUnlock } else { kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly };
            item.push((name(kSecAttrAccessible), name(when).into_CFType()));
            item.push((name(kSecAttrAccount), CFString::new(&key.id()).into_CFType()));
            item.push((name(kSecAttrLabel), CFString::new("Waft iCloud 同步").into_CFType()));
            item.push((name(kSecValueData), CFData::from_buffer(&key.to_bytes()).into_CFType()));
        }
        let item = CFDictionary::from_CFType_pairs(&item);
        match unsafe { SecItemAdd(item.as_concrete_TypeRef(), std::ptr::null_mut()) } {
            errSecSuccess | errSecDuplicateItem => Ok(()),
            status => Err(failed(status)),
        }
    }

    fn remove(&self, everywhere: bool) -> Result<(), String> {
        let query = CFDictionary::from_CFType_pairs(&self.query(everywhere));
        match unsafe { SecItemDelete(query.as_concrete_TypeRef()) } {
            errSecSuccess | errSecItemNotFound => Ok(()),
            status => Err(failed(status)),
        }
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Vec<String>> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl KeyRing for Keychain {
    fn keys(&self) -> Result<Vec<CloudKey>, String> {
        let mut keys = self.list(false)?;
        for key in self.list(true)? {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        Ok(keys)
    }

    fn keep(&self, key: &CloudKey) -> Result<(), String> {
        let id = key.id();
        if self.kept().contains(&id) {
            return Ok(());
        }
        self.add(key, false)?;
        self.add(key, true)?;
        self.kept().push(id);
        Ok(())
    }

    fn forget(&self, everywhere: bool) -> Result<(), String> {
        self.kept().clear();
        self.remove(false)?;
        if everywhere { self.remove(true) } else { Ok(()) }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// A slip in its name would take iCloud sync away from every Mac without a word.
    #[test]
    fn the_keychain_with_the_groups_is_found_by_name() {
        #[link(name = "Security", kind = "framework")]
        extern "C" {
            static kSecUseDataProtectionKeychain: CFStringRef;
        }
        assert_eq!(data_protection(), Some(name(unsafe { kSecUseDataProtectionKeychain })));
    }
}
