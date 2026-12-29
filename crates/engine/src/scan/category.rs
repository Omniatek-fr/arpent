use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    Video,
    Image,
    Audio,
    Document,
    Archive,
    /// ISO images and disks of virtual machines.
    DiskImage,
    Code,
    Program,
    Other,
}

impl Category {
    /// In the order of the discriminants.
    pub const ALL: [Self; 9] = [
        Self::Video,
        Self::Image,
        Self::Audio,
        Self::Document,
        Self::Archive,
        Self::DiskImage,
        Self::Code,
        Self::Program,
        Self::Other,
    ];
}

/// Category of a file from the extension of its name.
pub fn category_of(name: &str) -> Category {
    let Some((stem, ext)) = name.rsplit_once('.') else { return Category::Other };
    let mut buffer = [0u8; 12];
    let Some(lower) = buffer.get_mut(..ext.len()) else { return Category::Other };
    lower.copy_from_slice(ext.as_bytes());
    lower.make_ascii_lowercase();
    // `.gitignore`, `.zip`: a hidden file without extension.
    if stem.is_empty() {
        return Category::Other;
    }
    match &*lower {
        b"mp4" | b"m4v" | b"mkv" | b"avi" | b"mov" | b"wmv" | b"webm" | b"flv" | b"f4v" | b"mpg" | b"mpeg" | b"mpe"
        | b"m2v" | b"m2ts" | b"mts" | b"m2t" | b"vob" | b"ogv" | b"3gp" | b"3g2" | b"divx" | b"asf" | b"rm"
        | b"rmvb" | b"mxf" | b"dv" | b"braw" | b"r3d" | b"wtv" | b"insv" | b"lrv" | b"h264" | b"h265" | b"hevc" => {
            Category::Video
        }
        b"jpg" | b"jpeg" | b"jpe" | b"jfif" | b"png" | b"gif" | b"bmp" | b"tif" | b"tiff" | b"webp" | b"avif"
        | b"heic" | b"heif" | b"jxl" | b"jp2" | b"svg" | b"ico" | b"icns" | b"tga" | b"exr" | b"hdr" | b"dds"
        | b"psd" | b"psb" | b"xcf" | b"kra" | b"ai" | b"eps" | b"cdr" | b"indd" | b"afphoto" | b"afdesign" | b"af"
        | b"fig" | b"sketch" | b"raw" | b"cr2" | b"cr3" | b"crw" | b"nef" | b"nrw" | b"arw" | b"srf" | b"sr2"
        | b"dng" | b"orf" | b"rw2" | b"raf" | b"pef" | b"srw" | b"x3f" | b"3fr" | b"erf" | b"kdc" | b"dcr" | b"mrw"
        | b"iiq" | b"rwl" | b"gpr" | b"insp" => Category::Image,
        b"mp3" | b"flac" | b"wav" | b"wave" | b"aac" | b"m4a" | b"m4b" | b"ogg" | b"oga" | b"opus" | b"wma"
        | b"aif" | b"aiff" | b"alac" | b"ape" | b"wv" | b"mka" | b"mid" | b"midi" | b"ac3" | b"dts" | b"dsf"
        | b"dff" | b"amr" | b"caf" | b"flp" | b"als" | b"aup3" => Category::Audio,
        b"pdf" | b"doc" | b"docx" | b"docm" | b"dot" | b"dotx" | b"dotm" | b"odt" | b"ott" | b"fodt" | b"rtf"
        | b"txt" | b"md" | b"tex" | b"wpd" | b"wps" | b"pages" | b"xls" | b"xlsx" | b"xlsm" | b"xlsb" | b"xlt"
        | b"xltx" | b"ods" | b"ots" | b"csv" | b"tsv" | b"numbers" | b"ppt" | b"pptx" | b"pptm" | b"pps" | b"ppsx"
        | b"pot" | b"potx" | b"odp" | b"otp" | b"odg" | b"odb" | b"odf" | b"key" | b"epub" | b"mobi" | b"azw"
        | b"azw3" | b"djvu" | b"xps" | b"oxps" | b"ps" | b"cbz" | b"cbr" | b"vsd" | b"vsdx" | b"mpp" | b"pub"
        | b"one" | b"onepkg" | b"accdb" | b"mdb" | b"pst" | b"ost" | b"msg" | b"eml" | b"mbox" | b"ics" | b"vcf"
        | b"dwg" | b"dxf" | b"p7m" => Category::Document,
        b"zip" | b"zipx" | b"7z" | b"rar" | b"r00" | b"001" | b"tar" | b"gz" | b"tgz" | b"bz2" | b"tbz" | b"tbz2"
        | b"xz" | b"txz" | b"zst" | b"tzst" | b"lz" | b"lz4" | b"lzma" | b"lzh" | b"lha" | b"arj" | b"ace" | b"cab"
        | b"z" | b"br" | b"cpio" | b"sit" | b"sitx" | b"bak" | b"bkf" | b"tib" | b"tibx" | b"mrimg" | b"vbk"
        | b"vib" | b"vbm" | b"vma" | b"dump" => Category::Archive,
        b"iso" | b"img" | b"ima" | b"bin" | b"cue" | b"nrg" | b"mdf" | b"mds" | b"ccd" | b"udf" | b"dmg"
        | b"sparseimage" | b"vhd" | b"vhdx" | b"avhd" | b"avhdx" | b"vmdk" | b"vdi" | b"qcow" | b"qcow2" | b"qed"
        | b"hdd" | b"ova" | b"wim" | b"esd" | b"swm" | b"vmem" | b"vmsn" | b"gho" | b"squashfs" | b"chd" | b"wbfs"
        | b"rvz" | b"nsp" | b"xci" => Category::DiskImage,
        b"rs" | b"c" | b"h" | b"cc" | b"cpp" | b"cxx" | b"hpp" | b"hh" | b"cs" | b"java" | b"kt" | b"kts"
        | b"scala" | b"go" | b"py" | b"pyc" | b"pyi" | b"ipynb" | b"rb" | b"php" | b"js" | b"mjs" | b"cjs" | b"jsx"
        | b"ts" | b"tsx" | b"vue" | b"svelte" | b"html" | b"htm" | b"css" | b"scss" | b"sass" | b"less" | b"json"
        | b"jsonl" | b"json5" | b"xml" | b"xsl" | b"xsd" | b"yaml" | b"yml" | b"toml" | b"ini" | b"cfg" | b"conf"
        | b"sql" | b"sh" | b"bash" | b"zsh" | b"fish" | b"ps1" | b"psm1" | b"bat" | b"cmd" | b"vbs" | b"vb"
        | b"lua" | b"pl" | b"pm" | b"r" | b"jl" | b"swift" | b"m" | b"mm" | b"dart" | b"ex" | b"exs" | b"erl"
        | b"hs" | b"ml" | b"clj" | b"asm" | b"s" | b"f90" | b"pas" | b"gradle" | b"cmake" | b"mk" | b"proto"
        | b"graphql" | b"map" | b"wasm" | b"class" | b"o" | b"obj" | b"a" | b"lib" | b"rlib" | b"rmeta" | b"pdb"
        | b"patch" | b"diff" => Category::Code,
        b"exe" | b"msi" | b"msix" | b"msixbundle" | b"appx" | b"appxbundle" | b"msp" | b"msu" | b"com" | b"scr"
        | b"dll" | b"sys" | b"ocx" | b"drv" | b"so" | b"dylib" | b"ko" | b"deb" | b"rpm" | b"apk" | b"aab"
        | b"xapk" | b"ipa" | b"appimage" | b"flatpak" | b"snap" | b"run" | b"pkg" | b"jar" | b"war" | b"xpi"
        | b"crx" | b"vsix" | b"whl" => Category::Program,
        _ => Category::Other,
    }
}
