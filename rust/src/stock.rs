//! The stock FFXIDB routines the features call, located in the loaded
//! plugin image by byte signature when the shim calls `init`.
//!
//! Windower updates the plugin in place, and a new build moves every address
//! (1.2.3.14 -> 1.2.3.17 shifted the minimap code by 0xb10 and changed none
//! of it). So nothing here is an address: each routine has a signature
//! ([`crate::offsets::stock::ROUTINES`]) that must match exactly once in the
//! image, and the two TinyXML vftables are reached through their RTTI type
//! descriptors. A build that changed a routine fails to resolve by name,
//! `init` keeps the failure, and every hook then behaves as stock (the
//! exports report it once in the chat log). `//ffxidb stock` prints what was
//! found.

use crate::offsets::stock::{ROUTINES, VT_XML_ELEM_RTTI, VT_XML_TEXT_RTTI};
use crate::sig::Pattern;

/// Load addresses (base + RVA) of the stock routines, in `ROUTINES` order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Routines {
    pub settings_node: u32,
    pub get_bool: u32,
    pub set_bool: u32,
    pub sprite_create: u32,
    pub sprite_store: u32,
    pub map_coords: u32,
    pub map_record: u32,
    pub save_all: u32,
    pub xml_elem_ctor: u32,
    pub xml_comment_ctor: u32,
    pub xml_insert: u32,
    pub xml_elem_dtor: u32,
    pub xml_attr_dtor: u32,
    pub xml_node_dtor: u32,
    /// TiXmlElement's vftable (the writer restores it on its temporary
    /// before destroying it).
    pub vt_xml_elem: u32,
    /// TiXmlText's vftable (stamped on a TiXmlComment temporary so
    /// `InsertEndChild` clones a text node).
    pub vt_xml_text: u32,
}

impl Routines {
    /// `(name, address)` for every field, for the diagnostic print.
    pub fn entries(&self) -> Vec<(&'static str, u32)> {
        let mut v: Vec<(&'static str, u32)> = ROUTINES
            .iter()
            .zip(self.as_slice())
            .map(|((n, _), a)| (*n, a))
            .collect();
        v.push(("vt_xml_elem", self.vt_xml_elem));
        v.push(("vt_xml_text", self.vt_xml_text));
        v
    }

    fn as_slice(&self) -> [u32; 14] {
        [
            self.settings_node,
            self.get_bool,
            self.set_bool,
            self.sprite_create,
            self.sprite_store,
            self.map_coords,
            self.map_record,
            self.save_all,
            self.xml_elem_ctor,
            self.xml_comment_ctor,
            self.xml_insert,
            self.xml_elem_dtor,
            self.xml_attr_dtor,
            self.xml_node_dtor,
        ]
    }

    fn from_slice(a: [u32; 14], vt_xml_elem: u32, vt_xml_text: u32) -> Routines {
        Routines {
            settings_node: a[0],
            get_bool: a[1],
            set_bool: a[2],
            sprite_create: a[3],
            sprite_store: a[4],
            map_coords: a[5],
            map_record: a[6],
            save_all: a[7],
            xml_elem_ctor: a[8],
            xml_comment_ctor: a[9],
            xml_insert: a[10],
            xml_elem_dtor: a[11],
            xml_attr_dtor: a[12],
            xml_node_dtor: a[13],
            vt_xml_elem,
            vt_xml_text,
        }
    }
}

/// Resolve every routine in `image` (the plugin's loaded image, RVA-indexed,
/// as `engine::image_copy` returns it) loaded at `base`. On failure the
/// message names what did not match (once or at all).
pub fn resolve(base: u32, image: &[u8]) -> Result<Routines, String> {
    if image.len() < 0x1000 {
        return Err("the FFXIDB.dll image could not be read".into());
    }
    let mut addrs = [0u32; 14];
    let mut missing = Vec::new();
    for (i, (name, sig)) in ROUTINES.iter().enumerate() {
        let pat = Pattern::parse(sig).expect("signature table");
        match pat.find_unique(image) {
            Some(off) => addrs[i] = base + off as u32,
            None => missing.push(*name),
        }
    }
    let vt_elem = rtti_vftable(image, base, VT_XML_ELEM_RTTI);
    let vt_text = rtti_vftable(image, base, VT_XML_TEXT_RTTI);
    if vt_elem.is_none() {
        missing.push("vt_xml_elem");
    }
    if vt_text.is_none() {
        missing.push("vt_xml_text");
    }
    if !missing.is_empty() {
        return Err(format!(
            "this FFXIDB.dll build is not one the patch knows: no unique match for {}",
            missing.join(", ")
        ));
    }
    Ok(Routines::from_slice(
        addrs,
        vt_elem.unwrap_or(0),
        vt_text.unwrap_or(0),
    ))
}

fn rd32(image: &[u8], off: usize) -> Option<u32> {
    image
        .get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Offsets of every (unaligned) dword equal to `value`.
fn dword_refs(image: &[u8], value: u32) -> Vec<usize> {
    let needle = value.to_le_bytes();
    image
        .windows(4)
        .enumerate()
        .filter(|(_, w)| *w == needle)
        .map(|(i, _)| i)
        .collect()
}

/// An MSVC class's vftable through its RTTI: the type descriptor (`vftable
/// ptr, spare, name`) is referenced by the complete object locator
/// (`signature 0, offset 0, cdOffset, pTypeDescriptor, pClassDescriptor`),
/// whose address is the dword right before the vftable. `name` is the
/// decorated class name (`.?AVTiXmlElement@@`); the lookup wants exactly
/// one of each.
pub fn rtti_vftable(image: &[u8], base: u32, name: &str) -> Option<u32> {
    let mut z = name.as_bytes().to_vec();
    z.push(0);
    let names: Vec<usize> = image
        .windows(z.len())
        .enumerate()
        .filter(|(_, w)| *w == z.as_slice())
        .map(|(i, _)| i)
        .collect();
    let [name_off] = names.as_slice() else {
        return None;
    };
    let td_va = base.checked_add(name_off.checked_sub(8)? as u32)?;
    let mut found = Vec::new();
    for r in dword_refs(image, td_va) {
        let Some(col) = r.checked_sub(12) else {
            continue;
        };
        if rd32(image, col) != Some(0) || rd32(image, col + 4) != Some(0) {
            continue;
        }
        for p in dword_refs(image, base + col as u32) {
            found.push(base + p as u32 + 4);
        }
    }
    let [vft] = found.as_slice() else {
        return None;
    };
    Some(*vft)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(sig: &str) -> Vec<u8> {
        Pattern::parse(sig).unwrap().bytes
    }

    /// An image holding each routine's fixed bytes at its 1.2.3.17 RVA,
    /// plus RTTI for the two vftables.
    fn image_1_2_3_17() -> Vec<u8> {
        let mut img = vec![0xccu8; 0xc6000];
        let rvas = [
            0x0145c0, 0x026080, 0x025f20, 0x0669a0, 0x066be0, 0x0225c0, 0x022570, 0x023870,
            0x075360, 0x013950, 0x075600, 0x074e00, 0x03a2f0, 0x0756d0,
        ];
        for ((_, sig), rva) in ROUTINES.iter().zip(rvas) {
            let b = fixed(sig);
            img[rva..rva + b.len()].copy_from_slice(&b);
        }
        put_rtti(
            &mut img,
            0x1000_0000,
            ".?AVTiXmlElement@@",
            0x0c4af4,
            0x0bc5b0,
            0x0b62c4,
        );
        put_rtti(
            &mut img,
            0x1000_0000,
            ".?AVTiXmlText@@",
            0x0c45f0,
            0x0bbe8c,
            0x0af01c,
        );
        img
    }

    /// Type descriptor at `td`, complete object locator at `col`, the
    /// locator pointer at `vft - 4`.
    fn put_rtti(img: &mut [u8], base: u32, name: &str, td: usize, col: usize, vft: usize) {
        img[td..td + 8].copy_from_slice(&[0; 8]);
        let z = format!("{name}\0");
        img[td + 8..td + 8 + z.len()].copy_from_slice(z.as_bytes());
        let mut c = Vec::new();
        c.extend_from_slice(&0u32.to_le_bytes());
        c.extend_from_slice(&0u32.to_le_bytes());
        c.extend_from_slice(&0u32.to_le_bytes());
        c.extend_from_slice(&(base + td as u32).to_le_bytes());
        c.extend_from_slice(&0xdead_beefu32.to_le_bytes());
        img[col..col + c.len()].copy_from_slice(&c);
        img[vft - 4..vft].copy_from_slice(&(base + col as u32).to_le_bytes());
        img[vft..vft + 4].copy_from_slice(&0x1000_1000u32.to_le_bytes());
    }

    #[test]
    fn resolves_the_1_2_3_17_layout() {
        let r = resolve(0x1000_0000, &image_1_2_3_17()).unwrap();
        assert_eq!(r.settings_node, 0x1001_45c0);
        assert_eq!(r.get_bool, 0x1002_6080);
        assert_eq!(r.set_bool, 0x1002_5f20);
        assert_eq!(r.sprite_create, 0x1006_69a0);
        assert_eq!(r.save_all, 0x1002_3870);
        assert_eq!(r.xml_comment_ctor, 0x1001_3950);
        assert_eq!(r.xml_node_dtor, 0x1007_56d0);
        assert_eq!(r.vt_xml_elem, 0x100b_62c4);
        assert_eq!(r.vt_xml_text, 0x100a_f01c);
        assert_eq!(r.entries().len(), 16);
    }

    #[test]
    fn a_moved_image_resolves_to_the_moved_addresses() {
        // the same bytes 0x1000 later, loaded elsewhere: every address follows
        let img = image_1_2_3_17();
        let mut moved = vec![0xccu8; 0x1000];
        moved.extend_from_slice(&img);
        // RTTI holds absolute VAs, so it only survives a load-base change
        let r = resolve(0x0767_0000, &{
            let mut i = img.clone();
            // re-stamp the RTTI for the new base
            put_rtti(
                &mut i,
                0x0767_0000,
                ".?AVTiXmlElement@@",
                0x0c4af4,
                0x0bc5b0,
                0x0b62c4,
            );
            put_rtti(
                &mut i,
                0x0767_0000,
                ".?AVTiXmlText@@",
                0x0c45f0,
                0x0bbe8c,
                0x0af01c,
            );
            i
        })
        .unwrap();
        assert_eq!(r.settings_node, 0x0767_0000 + 0x0145c0);
        assert_eq!(r.vt_xml_elem, 0x0767_0000 + 0x0b62c4);
        // and the code signatures alone follow a shift inside the image
        let m = ROUTINES
            .iter()
            .map(|(_, s)| Pattern::parse(s).unwrap().find_unique(&moved).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(m[0], 0x0145c0 + 0x1000);
        assert_eq!(m[13], 0x0756d0 + 0x1000);
    }

    #[test]
    fn a_changed_or_duplicated_routine_fails_by_name() {
        let mut img = image_1_2_3_17();
        img[0x026080 + 3] ^= 0xff; // get_bool's head changed
        let b = fixed(ROUTINES[7].1); // a second save_all
        img[0x040000..0x040000 + b.len()].copy_from_slice(&b);
        let e = resolve(0x1000_0000, &img).unwrap_err();
        assert!(e.contains("get_bool"), "{e}");
        assert!(e.contains("save_all"), "{e}");
        assert!(!e.contains("set_bool"), "{e}");
        assert!(resolve(0x1000_0000, &[]).is_err());
    }

    #[test]
    fn rtti_wants_one_descriptor_and_one_locator() {
        let mut img = image_1_2_3_17();
        assert_eq!(rtti_vftable(&img, 0x1000_0000, ".?AVNothing@@"), None);
        // a second locator pointer for the same class
        img[0x0b7000..0x0b7004].copy_from_slice(&(0x1000_0000u32 + 0x0bc5b0).to_le_bytes());
        assert_eq!(rtti_vftable(&img, 0x1000_0000, ".?AVTiXmlElement@@"), None);
        assert_eq!(
            rtti_vftable(&img, 0x1000_0000, ".?AVTiXmlText@@"),
            Some(0x100a_f01c)
        );
    }
}
