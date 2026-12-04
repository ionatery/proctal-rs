//! Set/get/delete round trip on a throwaway account.
#[cfg(windows)]
fn main() {
    let p = proctal_platform::platform();
    let acct = "proctal-selftest-throwaway";
    println!("set: {:?}", p.secrets.set(acct, Some("s3cret-value")));
    println!("get: {:?}", p.secrets.get(acct));
    println!("delete: {:?}", p.secrets.set(acct, None));
    println!("get after delete: {:?}", p.secrets.get(acct));
    println!("delete again: {:?}", p.secrets.set(acct, None));
}
#[cfg(not(windows))]
fn main() {}
