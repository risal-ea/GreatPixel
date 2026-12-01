//! Unity: texture `.meta` with the sheet sliced into named sprites (point filtering, no
//! compression), plus an AnimationClip (`.anim`) per tag that swaps `SpriteRenderer.m_Sprite`.
//! IDs are derived from names, so re-exporting keeps references stable in the Unity project.

use crate::{OutputFile, fnv1a, sheet::Sheet};
use gp_core::{Sprite, anim};
use std::fmt::Write;

/// Unity's class id for SpriteRenderer, and the type id of sprite references.
const SPRITE_RENDERER: u32 = 212;

fn guid(name: &str) -> String {
    format!("{:016x}{:016x}", fnv1a(name, 0x51), fnv1a(name, 0xa7))
}

/// Stable per-sprite id (positive, like Unity's own).
fn internal_id(texture: &str, frame: usize) -> i64 {
    (fnv1a(&format!("{texture}#{frame}"), 0x33) >> 1) as i64
}

pub fn files(sprite: &Sprite, sheet: &Sheet, base: &str, ppu: u32, tag: Option<&str>) -> Vec<OutputFile> {
    let png = format!("{base}.png");
    let tex_guid = guid(&png);
    let mut out = vec![OutputFile { name: format!("{png}.meta"), bytes: meta(sheet, base, &png, &tex_guid, ppu).into_bytes() }];
    let s = &sprite.structure;
    for t in s.tags.iter().filter(|t| tag.is_none_or(|n| n == t.name)) {
        let seq: Vec<usize> = anim::sequence(Some(t), s.frames.len()).into_iter().filter(|&i| sheet.frame(i).is_some()).collect();
        out.push(OutputFile { name: format!("{}.anim", file_safe(&t.name)), bytes: clip(sprite, &t.name, &seq, &png, &tex_guid).into_bytes() });
    }
    out
}

fn file_safe(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

fn meta(sheet: &Sheet, base: &str, png: &str, tex_guid: &str, ppu: u32) -> String {
    let mut sprites = String::new();
    let mut table = String::new();
    let h = sheet.image.height();
    for f in &sheet.frames {
        let name = format!("{base}_{}", f.frame);
        let id = internal_id(png, f.frame);
        let r = &f.rect;
        // Unity's texture origin is bottom-left.
        let _ = write!(
            sprites,
            "    - serializedVersion: 2\n      name: {name}\n      rect:\n        serializedVersion: 2\n        x: {}\n        y: {}\n        width: {}\n        height: {}\n      alignment: 0\n      pivot: {{x: 0.5, y: 0.5}}\n      border: {{x: 0, y: 0, z: 0, w: 0}}\n      outline: []\n      physicsShape: []\n      tessellationDetail: 0\n      bones: []\n      spriteID: {}\n      internalID: {id}\n      vertices: []\n      indices: \n      edges: []\n      weights: []\n",
            r.x,
            h - r.y - r.h,
            r.w,
            r.h,
            guid(&name)
        );
        let _ = writeln!(table, "      {name}: {id}");
    }
    format!(
        "fileFormatVersion: 2\nguid: {tex_guid}\nTextureImporter:\n  internalIDToNameTable: []\n  externalObjects: {{}}\n  serializedVersion: 12\n  mipmaps:\n    enableMipMap: 0\n  isReadable: 0\n  textureFormat: 1\n  maxTextureSize: 8192\n  textureSettings:\n    serializedVersion: 2\n    filterMode: 0\n    aniso: 1\n    mipBias: 0\n    wrapU: 1\n    wrapV: 1\n    wrapW: 1\n  nPOTScale: 0\n  alphaUsage: 1\n  alphaIsTransparency: 1\n  spriteMode: 2\n  spriteExtrude: 1\n  spriteMeshType: 0\n  alignment: 0\n  spritePivot: {{x: 0.5, y: 0.5}}\n  spritePixelsToUnits: {ppu}\n  spriteGenerateFallbackPhysicsShape: 1\n  textureType: 8\n  textureShape: 1\n  platformSettings:\n  - serializedVersion: 3\n    buildTarget: DefaultTexturePlatform\n    maxTextureSize: 8192\n    textureFormat: -1\n    textureCompression: 0\n    compressionQuality: 50\n    crunchedCompression: 0\n  spriteSheet:\n    serializedVersion: 2\n    sprites:\n{sprites}    outline: []\n    physicsShape: []\n    bones: []\n    spriteID: \n    internalID: 0\n    vertices: []\n    indices: \n    edges: []\n    weights: []\n    secondaryTextures: []\n    nameFileIdTable:\n{table}  spritePackingTag: \n  pSDRemoveMatte: 0\n  userData: \n  assetBundleName: \n  assetBundleVariant: \n"
    )
}

fn clip(sprite: &Sprite, name: &str, seq: &[usize], png: &str, tex_guid: &str) -> String {
    let frames = &sprite.structure.frames;
    let sprite_ref = |i: usize| format!("{{fileID: {}, guid: {tex_guid}, type: 3}}", internal_id(png, i));
    let mut keys = String::new();
    let mut t = 0.0f64;
    for &i in seq {
        let _ = write!(keys, "    - time: {t:.4}\n      value: {}\n", sprite_ref(i));
        t += frames[i].duration_ms as f64 / 1000.0;
    }
    // Repeat the last sprite at the end so the final frame keeps its full duration.
    if let Some(&last) = seq.last() {
        let _ = write!(keys, "    - time: {t:.4}\n      value: {}\n", sprite_ref(last));
    }
    let mapping: String = seq.iter().map(|&i| format!("    - {}\n", sprite_ref(i))).collect();
    format!(
        "%YAML 1.1\n%TAG !u! tag:unity3d.com,2011:\n--- !u!74 &7400000\nAnimationClip:\n  m_ObjectHideFlags: 0\n  m_CorrespondingSourceObject: {{fileID: 0}}\n  m_PrefabInstance: {{fileID: 0}}\n  m_PrefabAsset: {{fileID: 0}}\n  m_Name: {name}\n  serializedVersion: 7\n  m_Legacy: 0\n  m_Compressed: 0\n  m_UseHighQualityCurve: 1\n  m_RotationCurves: []\n  m_CompressedRotationCurves: []\n  m_EulerCurves: []\n  m_PositionCurves: []\n  m_ScaleCurves: []\n  m_FloatCurves: []\n  m_PPtrCurves:\n  - curve:\n{keys}    attribute: m_Sprite\n    path: \n    classID: {SPRITE_RENDERER}\n    script: {{fileID: 0}}\n    flags: 2\n  m_SampleRate: 60\n  m_WrapMode: 0\n  m_Bounds:\n    m_Center: {{x: 0, y: 0, z: 0}}\n    m_Extent: {{x: 0, y: 0, z: 0}}\n  m_ClipBindingConstant:\n    genericBindings:\n    - serializedVersion: 2\n      path: 0\n      attribute: 0\n      script: {{fileID: 0}}\n      typeID: {SPRITE_RENDERER}\n      customType: 23\n      isPPtrCurve: 1\n      isIntCurve: 0\n      isSerializeReferenceCurve: 0\n    pptrCurveMapping:\n{mapping}  m_AnimationClipSettings:\n    serializedVersion: 2\n    m_AdditiveReferencePoseClip: {{fileID: 0}}\n    m_AdditiveReferencePoseTime: 0\n    m_StartTime: 0\n    m_StopTime: {t:.4}\n    m_OrientationOffsetY: 0\n    m_Level: 0\n    m_CycleOffset: 0\n    m_HasAdditiveReferencePose: 0\n    m_LoopTime: 1\n    m_LoopBlend: 0\n    m_LoopBlendOrientation: 0\n    m_LoopBlendPositionY: 0\n    m_LoopBlendPositionXZ: 0\n    m_KeepOriginalOrientation: 0\n    m_KeepOriginalPositionY: 1\n    m_KeepOriginalPositionXZ: 0\n    m_HeightFromFeet: 0\n    m_Mirror: 0\n  m_EditorCurves: []\n  m_EulerEditorCurves: []\n  m_HasGenericRootTransform: 0\n  m_HasMotionFloatCurves: 0\n  m_Events: []\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{sheet, test_util::sprite};

    #[test]
    fn meta_slices_with_bottom_left_origin_and_clip_references_them() {
        let s = sprite();
        let sh = sheet::build(&s, &sheet::SheetOptions { columns: 3, ..Default::default() }, None).unwrap();
        let files = files(&s, &sh, "hero", 16, None);
        let meta = String::from_utf8(files[0].bytes.clone()).unwrap();
        assert!(meta.contains("spriteMode: 2") && meta.contains("filterMode: 0") && meta.contains("spritePixelsToUnits: 16"));
        assert_eq!(meta.matches("name: hero_").count(), 3);
        assert!(meta.contains("        y: 0\n"), "single row: y flips to 0");
        let clip = String::from_utf8(files[1].bytes.clone()).unwrap();
        assert!(clip.contains("m_Name: walk") && clip.contains(&format!("guid: {}", guid("hero.png"))));
        assert!(clip.contains(&format!("fileID: {}", internal_id("hero.png", 1))));
        assert!(clip.contains("m_StopTime: 0.2000"), "2 frames × 100 ms");
        // Stable ids across exports.
        assert_eq!(guid("hero.png"), guid("hero.png"));
    }
}
