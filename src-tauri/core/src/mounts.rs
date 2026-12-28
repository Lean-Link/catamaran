//! Mount points, free space and permissions: what drive letters, the free space call and the
//! `rahs` attributes are on Windows, for the builds on macOS and Linux.
//!
//! The parsing and the rules are plain functions that build and are tested on every system;
//! only the calls into the system (`statvfs`, reading the mount table) are `cfg(unix)`.

/// One line of the system's mount table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    /// What is mounted: `/dev/sda2`, `server:/export`, `tmpfs`.
    pub device: String,
    /// Where: `/`, `/media/me/STICK`.
    pub dir: String,
    /// The file system's name: `ext4`, `nfs4`, `apfs`.
    pub fs: String,
}

/// A mount point as the drive list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    pub root: String,
    pub label: String,
    /// "fixed", "removable", "network" or "cdrom", as for Windows drives.
    pub kind: &'static str,
}

/// Reads a mount table written like Linux' `/proc/self/mounts`: `device dir type options…`,
/// one mount per line.
pub fn parse_mounts(text: &str) -> Vec<Mount> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_ascii_whitespace();
            let device = unescape(parts.next()?);
            let dir = unescape(parts.next()?);
            let fs = parts.next()?.to_string();
            dir.starts_with('/').then_some(Mount { device, dir, fs })
        })
        .collect()
}

/// The table writes a space, tab, line break or backslash in a name as `\` and three octal
/// digits (`\040` is a space).
fn unescape(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let digits = bytes.get(i + 1..i + 4).filter(|d| bytes[i] == b'\\' && d.iter().all(|b| (b'0'..=b'7').contains(b)));
        let value = digits.map(|d| d.iter().fold(0u32, |n, b| n * 8 + u32::from(b - b'0')));
        match value {
            Some(v) if v <= 0xFF => {
                out.push(v as u8);
                i += 4;
            }
            _ => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// File systems that reach another computer.
const NETWORK: [&str; 14] =
    ["nfs", "nfs4", "cifs", "smb3", "smbfs", "afpfs", "webdav", "davfs", "ncpfs", "ceph", "glusterfs", "fuse.sshfs", "fuse.rclone", "fuse.davfs2"];
/// CDs and DVDs.
const DISC: [&str; 3] = ["iso9660", "udf", "cd9660"];
/// Real file systems whose device isn't a `/dev/…` path: ZFS pools, and Windows' drives as
/// seen from inside WSL.
const NO_DEVICE: [&str; 4] = ["zfs", "9p", "drvfs", "virtiofs"];
/// Where the system mounts things for itself: never a "drive".
/// (`/System` is macOS: its data, swap and start-up volumes are mounted under `/System/Volumes`.)
const SYSTEM_TREES: [&str; 14] = ["/proc", "/sys", "/dev", "/run", "/snap", "/boot", "/efi", "/var", "/usr", "/etc", "/tmp", "/nix", "/private", "/System"];
/// Where sticks, cards and network folders are mounted for the user.
const USER_TREES: [&str; 4] = ["/media", "/run/media", "/mnt", "/Volumes"];

/// `path` is `dir` itself or lies below it.
fn under(path: &str, dir: &str) -> bool {
    path == dir || (path.starts_with(dir) && path.as_bytes().get(dir.len()) == Some(&b'/'))
}

fn in_user_tree(dir: &str) -> bool {
    USER_TREES.iter().any(|t| under(dir, t) && dir != *t)
}

/// Whether a mount belongs in the drive list: the root, and the real disks, sticks, discs
/// and network folders. The many mounts a system keeps for itself (`/proc`, `/sys`, snaps,
/// the boot partition, temporary memory disks) stay out.
pub fn shown(mount: &Mount) -> bool {
    let (dir, fs) = (mount.dir.as_str(), mount.fs.as_str());
    if dir == "/" {
        return true;
    }
    if !in_user_tree(dir) && SYSTEM_TREES.iter().any(|t| under(dir, t)) {
        return false;
    }
    if NETWORK.contains(&fs) || DISC.contains(&fs) || NO_DEVICE.contains(&fs) {
        return true;
    }
    if fs == "squashfs" || fs == "autofs" {
        return false; // program packages, and mount points nothing is mounted on yet
    }
    mount.device.starts_with("/dev/") || (fs.starts_with("fuse") && in_user_tree(dir))
}

/// "network", "cdrom", "removable" (mounted where the system puts sticks and cards) or "fixed".
pub fn kind_of(mount: &Mount) -> &'static str {
    let fs = mount.fs.as_str();
    if NETWORK.contains(&fs) {
        "network"
    } else if DISC.contains(&fs) {
        "cdrom"
    } else if ["/media", "/run/media", "/Volumes"].iter().any(|t| under(&mount.dir, t)) {
        "removable"
    } else {
        "fixed"
    }
}

/// A mount point's name for the drive list: its last folder name; none for the root.
pub fn label_of(dir: &str) -> String {
    dir.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string()
}

/// The drive list: the root first, the others by path. A folder that is mounted over more
/// than once counts once, as what was mounted last.
pub fn volumes(mounts: &[Mount]) -> Vec<Volume> {
    let mut list: Vec<Volume> = Vec::new();
    for mount in mounts.iter().rev().filter(|m| shown(m)) {
        if !list.iter().any(|v| v.root == mount.dir) {
            list.push(Volume { root: mount.dir.clone(), label: label_of(&mount.dir), kind: kind_of(mount) });
        }
    }
    list.sort_by(|a, b| (a.root != "/", &a.root).cmp(&(b.root != "/", &b.root)));
    list
}

/// The mount `path` lies on: the longest mount point that is `path` or a folder above it
/// (the last one, when a folder is mounted over).
pub fn mount_of<'a>(path: &str, mounts: &'a [Mount]) -> Option<&'a Mount> {
    let path = if path.len() > 1 { path.trim_end_matches('/') } else { path };
    // (from the last mount back, so of two on one folder the later one is found first)
    mounts.iter().rev().filter(|m| m.dir == "/" || under(path, &m.dir)).min_by_key(|m| std::cmp::Reverse(m.dir.len()))
}

/// Permission bits as `ls -l` writes them: `rwxr-xr-x`, with `s` / `t` for set-user-id,
/// set-group-id and the sticky bit (capital when the execute bit under it is off).
pub fn mode_text(mode: u32) -> String {
    let mut out = String::with_capacity(9);
    for (shift, special, mark) in [(6, 0o4000, 's'), (3, 0o2000, 's'), (0, 0o1000, 't')] {
        let bits = (mode >> shift) & 7;
        out.push(if bits & 4 != 0 { 'r' } else { '-' });
        out.push(if bits & 2 != 0 { 'w' } else { '-' });
        out.push(match (mode & special != 0, bits & 1 != 0) {
            (true, true) => mark,
            (true, false) => mark.to_ascii_uppercase(),
            (false, true) => 'x',
            (false, false) => '-',
        });
    }
    out
}

/// The mounts of this computer.
#[cfg(unix)]
pub fn mounts() -> Vec<Mount> {
    system::mounts()
}

/// Free (for this user) and total bytes of the file system `path` lies on.
#[cfg(unix)]
pub fn space(path: &std::path::Path) -> std::io::Result<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: `c_path` is NUL-terminated and `stat` is room for one statvfs, which the call fills.
    if unsafe { libc::statvfs(c_path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: statvfs returned 0, so it wrote the whole structure.
    let stat = unsafe { stat.assume_init() };
    let unit = if stat.f_frsize > 0 { stat.f_frsize as u64 } else { stat.f_bsize as u64 };
    Ok(((stat.f_bavail as u64).saturating_mul(unit), (stat.f_blocks as u64).saturating_mul(unit)))
}

#[cfg(all(unix, not(target_vendor = "apple")))]
mod system {
    use super::{parse_mounts, Mount};

    /// Linux keeps the table as a file; a system without it shows the root alone.
    pub fn mounts() -> Vec<Mount> {
        let table = std::fs::read_to_string("/proc/self/mounts").map(|text| parse_mounts(&text)).unwrap_or_default();
        if table.is_empty() {
            vec![Mount { device: String::new(), dir: "/".into(), fs: String::new() }]
        } else {
            table
        }
    }
}

#[cfg(all(unix, target_vendor = "apple"))]
mod system {
    use super::Mount;
    use std::ffi::CStr;

    /// macOS has no table file: `getfsstat` gives the mounts.
    pub fn mounts() -> Vec<Mount> {
        let root = || vec![Mount { device: String::new(), dir: "/".into(), fs: String::new() }];
        // SAFETY: a null buffer asks only for the number of mounts.
        let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
        if count <= 0 {
            return root();
        }
        // Room for a few more, in case something is mounted between the two calls.
        let mut list: Vec<libc::statfs> = Vec::with_capacity(count as usize + 8);
        let bytes = (list.capacity() * std::mem::size_of::<libc::statfs>()) as libc::c_int;
        // SAFETY: the buffer has `bytes` bytes of room; the call writes at most that and
        // returns how many entries it filled.
        let filled = unsafe { libc::getfsstat(list.as_mut_ptr(), bytes, libc::MNT_NOWAIT) };
        if filled <= 0 {
            return root();
        }
        // SAFETY: `filled` entries were written, and `filled` is at most the capacity.
        unsafe { list.set_len((filled as usize).min(list.capacity())) };
        // SAFETY (each): the three names are NUL-terminated character arrays inside the entry.
        let text = |chars: &[libc::c_char]| unsafe { CStr::from_ptr(chars.as_ptr()) }.to_string_lossy().into_owned();
        list.iter().map(|m| Mount { device: text(&m.f_mntfromname), dir: text(&m.f_mntonname), fs: text(&m.f_fstypename) }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "\
sysfs /sys sysfs rw,nosuid,nodev,noexec,relatime 0 0
proc /proc proc rw,nosuid,nodev,noexec,relatime 0 0
udev /dev devtmpfs rw,nosuid,relatime,size=8104480k 0 0
tmpfs /run tmpfs rw,nosuid,nodev,noexec,relatime,size=1630084k 0 0
/dev/nvme0n1p2 / ext4 rw,relatime,errors=remount-ro 0 0
tmpfs /tmp tmpfs rw,nosuid,nodev 0 0
/dev/loop3 /snap/core22/1380 squashfs ro,nodev,relatime 0 0
/dev/nvme0n1p1 /boot/efi vfat rw,relatime 0 0
/dev/sda1 /home ext4 rw,relatime 0 0
/dev/sdb1 /media/me/USB\\040STICK vfat rw,nosuid,nodev,relatime 0 0
/dev/sr0 /media/me/Film udf ro,nosuid,nodev,relatime 0 0
nas:/export/films /mnt/films nfs4 rw,relatime 0 0
//nas/docs /mnt/docs cifs rw,relatime 0 0
me@host:/srv /home/me/remote fuse.sshfs rw,nosuid,nodev,relatime 0 0
portal /run/user/1000/doc fuse.portal rw,nosuid,nodev,relatime 0 0
gvfsd-fuse /run/user/1000/gvfs fuse.gvfsd-fuse rw,nosuid,nodev,relatime 0 0
/dev/sdc1 /run/media/me/CARD exfat rw,nosuid,nodev,relatime 0 0
C:\\134 /mnt/c 9p rw,noatime,dirsync 0 0
tank/data /tank/data zfs rw,xattr,noacl 0 0
systemd-1 /mnt/auto autofs rw,relatime 0 0
broken line
";

    #[test]
    fn the_mount_table_is_read_with_its_escapes() {
        let mounts = parse_mounts(TABLE);
        assert_eq!(mounts.len(), 20, "the line without a mount point is left out");
        assert_eq!(mounts[4], Mount { device: "/dev/nvme0n1p2".into(), dir: "/".into(), fs: "ext4".into() });
        assert_eq!(mounts[9].dir, "/media/me/USB STICK");
        assert_eq!(mounts[17].device, "C:\\");
        assert_eq!(unescape("a\\011b\\134c\\04"), "a\tb\\c\\04", "an unfinished escape stays as written");
        assert_eq!(unescape("caf\\303\\251"), "café");
        assert_eq!(unescape("x\\777"), "x\\777", "more than a byte isn't an escape");
    }

    #[test]
    fn the_drive_list_has_the_real_volumes_only() {
        let list = volumes(&parse_mounts(TABLE));
        let shown: Vec<(&str, &str, &str)> = list.iter().map(|v| (v.root.as_str(), v.label.as_str(), v.kind)).collect();
        assert_eq!(
            shown,
            [
                ("/", "", "fixed"),
                ("/home", "home", "fixed"),
                ("/home/me/remote", "remote", "network"),
                ("/media/me/Film", "Film", "cdrom"),
                ("/media/me/USB STICK", "USB STICK", "removable"),
                ("/mnt/c", "c", "fixed"),
                ("/mnt/docs", "docs", "network"),
                ("/mnt/films", "films", "network"),
                ("/run/media/me/CARD", "CARD", "removable"),
                ("/tank/data", "data", "fixed"),
            ]
        );
    }

    /// What `getfsstat` gives on a Mac (macOS 15), written as a table: the system's own volumes
    /// under `/System/Volumes`, a memory stick, a disk image and a network folder.
    #[test]
    fn a_mac_shows_its_root_and_what_is_under_volumes() {
        let table = "\
/dev/disk3s1s1 / apfs
devfs /dev devfs
/dev/disk3s6 /System/Volumes/VM apfs
/dev/disk3s2 /System/Volumes/Preboot apfs
/dev/disk3s4 /System/Volumes/Update apfs
/dev/disk1s2 /System/Volumes/xarts apfs
/dev/disk1s1 /System/Volumes/iSCPreboot apfs
/dev/disk1s3 /System/Volumes/Hardware apfs
/dev/disk3s5 /System/Volumes/Data apfs
map\\040auto_home /System/Volumes/Data/home autofs
/dev/disk4s1 /Volumes/STICK msdos
/dev/disk5s1 /Volumes/Catamaran hfs
//me@nas/docs /Volumes/docs smbfs
/dev/disk3s3 /private/var/folders/zz/T/AppTranslocation/1234 apfs
";
        let mounts = parse_mounts(table);
        let list = volumes(&mounts);
        let shown: Vec<(&str, &str, &str)> = list.iter().map(|v| (v.root.as_str(), v.label.as_str(), v.kind)).collect();
        assert_eq!(
            shown,
            [("/", "", "fixed"), ("/Volumes/Catamaran", "Catamaran", "removable"), ("/Volumes/STICK", "STICK", "removable"), ("/Volumes/docs", "docs", "network")]
        );
        assert_eq!(mount_of("/Users/me/x", &mounts).unwrap().dir, "/");
    }

    #[test]
    fn a_folder_mounted_over_counts_once_as_the_last_mount() {
        let table = "/dev/sda1 /data ext4 rw 0 0\nnas:/data /data nfs rw 0 0\n/dev/sda2 / ext4 rw 0 0\n";
        let list = volumes(&parse_mounts(table));
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].root.as_str(), list[1].root.as_str(), list[1].kind), ("/", "/data", "network"));
        assert_eq!(mount_of("/data/x", &parse_mounts(table)).unwrap().fs, "nfs");
    }

    #[test]
    fn a_path_lies_on_its_longest_mount_point() {
        let mounts = parse_mounts(TABLE);
        let on = |path: &str| mount_of(path, &mounts).map(|m| m.dir.clone());
        assert_eq!(on("/home/me/Pictures").as_deref(), Some("/home"));
        assert_eq!(on("/home/me/remote/x/y").as_deref(), Some("/home/me/remote"));
        assert_eq!(on("/home/me/remote/").as_deref(), Some("/home/me/remote"));
        assert_eq!(on("/homework").as_deref(), Some("/"), "a name that only begins the same isn't inside");
        assert_eq!(on("/").as_deref(), Some("/"));
        assert_eq!(on("/media/me/USB STICK/a b").as_deref(), Some("/media/me/USB STICK"));
        assert_eq!(mount_of("/x", &[]), None);
    }

    #[test]
    fn permissions_read_like_ls() {
        assert_eq!(mode_text(0o755), "rwxr-xr-x");
        assert_eq!(mode_text(0o644), "rw-r--r--");
        assert_eq!(mode_text(0o000), "---------");
        assert_eq!(mode_text(0o777), "rwxrwxrwx");
        assert_eq!(mode_text(0o4755), "rwsr-xr-x");
        assert_eq!(mode_text(0o2644), "rw-r-Sr--");
        assert_eq!(mode_text(0o1777), "rwxrwxrwt");
        assert_eq!(mode_text(0o1776), "rwxrwxrwT");
        assert_eq!(mode_text(0o100644), "rw-r--r--", "the file type bits above are ignored");
    }

    #[cfg(unix)]
    #[test]
    fn this_computer_has_a_root_with_space() {
        let table = mounts();
        assert!(table.iter().any(|m| m.dir == "/"), "{table:?}");
        assert_eq!(volumes(&table).first().map(|v| v.root.as_str()), Some("/"));
        let (free, total) = space(&std::env::temp_dir()).unwrap();
        assert!(total > 0 && free <= total, "{free} of {total}");
        assert!(space(std::path::Path::new("/no/such/folder/here")).is_err());
    }
}
