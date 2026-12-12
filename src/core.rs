//! Πυρήνας επισκευής MP3: ανάλυση ID3/MPEG, καθαρισμός, ξαναγράψιμο tag.
use encoding_rs::{UTF_16BE, UTF_16LE, WINDOWS_1253};

#[derive(Clone)]
pub struct Opts {
    pub v4: bool,         // ID3v2.4 αντί για v2.3
    pub greek: bool,      // παλιά ελληνικά (Windows-1253)
    pub trim: bool,       // αφαίρεση ID3v1/APE/σκουπιδιών στο τέλος
    pub fix_gaps: bool,   // αφαίρεση κατεστραμμένων τμημάτων ανάμεσα στα frames
    pub xing: bool,       // προσθήκη/διόρθωση Xing/Info header
    pub keep_other: bool, // κράτα PRIV, GEOB κλπ.
    pub from_name: bool,  // συμπλήρωση κενών tags από το όνομα αρχείου
    pub only_bad: bool,   // επισκευή μόνο όσων έχουν προβλήματα
}
impl Default for Opts {
    fn default() -> Self {
        Opts { v4: false, greek: true, trim: true, fix_gaps: true, xing: true, keep_other: false, from_name: false, only_bad: false }
    }
}

#[derive(Clone, Default)]
pub struct Report {
    pub issues: Vec<(char, String)>,        // 'e' σφάλμα, 'w' προειδοποίηση, 'i' πληροφορία
    pub frames: Vec<(String, usize, String)>, // όλα τα frames: id, bytes, τιμή
    pub bad: bool,
}
impl Report {
    pub fn problems(&self) -> usize { self.issues.iter().filter(|x| x.0 != 'i').count() }
}

struct Pic { typ: u8, data: Vec<u8>, mime: &'static str }
#[derive(Default)]
struct M {
    f: Vec<(String, String)>,
    tx: Vec<(String, String)>,
    cm: Vec<(String, String, String)>,
    ly: Vec<(String, String, String)>,
    ap: Vec<Pic>,
    raw: Vec<(String, Vec<u8>)>,
    drop: Vec<String>,
    rep: Report,
}
impl M {
    fn issue(&mut self, l: char, t: &str) {
        if !self.rep.issues.iter().any(|x| x.1 == t) { self.rep.issues.push((l, t.to_string())); }
    }
    fn get(&self, k: &str) -> Option<&String> { self.f.iter().find(|x| x.0 == k).map(|x| &x.1) }
    fn has(&self, k: &str) -> bool { self.get(k).is_some() }
}

const VALID: &[&str] = &["TALB","TBPM","TCOM","TCON","TCOP","TDAT","TENC","TEXT","TIME","TIT1","TIT2","TIT3","TKEY","TLAN","TMED","TOAL","TOPE","TPE1","TPE2","TPE3","TPE4","TPOS","TPUB","TRCK","TSRC","TYER","TORY","TOLY","TOFN","TOWN","TRDA","TRSN","TRSO","TSIZ"];

fn latin1(b: &[u8]) -> String { b.iter().map(|&c| c as char).collect() }
fn ss(b: &[u8]) -> usize { ((b[0] & 127) as usize) << 21 | ((b[1] & 127) as usize) << 14 | ((b[2] & 127) as usize) << 7 | (b[3] & 127) as usize }
fn be32(b: &[u8]) -> usize { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize }
fn unsync(b: &[u8]) -> Vec<u8> {
    let mut r = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() { r.push(b[i]); if b[i] == 255 && i + 1 < b.len() && b[i + 1] == 0 { i += 1; } i += 1; }
    r
}

fn txt(b: &[u8], e: u8, o: &Opts) -> (String, bool) {
    let mut bad = false;
    let s = match e {
        1 | 2 => {
            let (mut le, mut bb) = (e == 1, b);
            if b.len() >= 2 && b[0] == 0xFF && b[1] == 0xFE { bb = &b[2..]; le = true; }
            else if b.len() >= 2 && b[0] == 0xFE && b[1] == 0xFF { bb = &b[2..]; le = false; }
            else if e == 1 && b.len() > 1 { bad = true; }
            (if le { UTF_16LE } else { UTF_16BE }).decode_without_bom_handling(bb).0.into_owned()
        }
        3 => String::from_utf8_lossy(b).into_owned(),
        _ => match std::str::from_utf8(b) {
            Ok(x) => x.to_string(),
            Err(_) => if o.greek { WINDOWS_1253.decode_without_bom_handling(b).0.into_owned() } else { latin1(b) },
        },
    };
    (s.trim_start_matches('\u{feff}').trim_end_matches('\0').to_string(), bad)
}

fn cut(b: &[u8], p: usize, e: u8) -> (&[u8], usize) {
    let p = p.min(b.len());
    let mut i = p;
    if e != 1 && e != 2 {
        while i < b.len() && b[i] != 0 { i += 1; }
        return (&b[p..i], (i + 1).min(b.len()));
    }
    while i + 1 < b.len() && (b[i] != 0 || b[i + 1] != 0) { i += 2; }
    (&b[p..i.min(b.len())], (i + 2).min(b.len()))
}

fn m2(id: &str) -> String {
    match id {
        "TT2"=>"TIT2","TP1"=>"TPE1","TAL"=>"TALB","TP2"=>"TPE2","TYE"=>"TYER","TRK"=>"TRCK","TPA"=>"TPOS","TCO"=>"TCON","TCM"=>"TCOM",
        "TXX"=>"TXXX","COM"=>"COMM","ULT"=>"USLT","PIC"=>"APIC","POP"=>"POPM","CNT"=>"PCNT","UFI"=>"UFID","TCR"=>"TCOP","TEN"=>"TENC",
        "TT1"=>"TIT1","TT3"=>"TIT3","TP3"=>"TPE3","TP4"=>"TPE4","TPB"=>"TPUB","TBP"=>"TBPM","TKE"=>"TKEY","TLA"=>"TLAN","TRC"=>"TSRC",
        x => x,
    }.to_string()
}

fn summarize(id: &str, d: &[u8], o: &Opts) -> String {
    let e = d[0];
    if id.starts_with('T') && id != "TXXX" {
        return txt(&d[1..], e, o).0.split('\0').filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" / ");
    }
    match id {
        "TXXX" => { let (a, p) = cut(d, 1, e); format!("{} = {}", txt(a, e, o).0, txt(&d[p..], e, o).0) }
        "COMM" | "USLT" if d.len() > 4 => { let (_, p) = cut(d, 4, e); format!("[{}] {}", latin1(&d[1..4]), txt(&d[p..], e, o).0) }
        "APIC" => format!("εικόνα, {:.1} KB", d.len() as f32 / 1024.0),
        _ if id.starts_with('W') && id != "WXXX" => latin1(d),
        _ => "δυαδικά δεδομένα".to_string(),
    }
}

fn absorb(m: &mut M, id: &str, d: &[u8], o: &Opts, v2: bool) {
    let e = d[0];
    if id.starts_with('T') && id != "TXXX" {
        let (s, bad) = txt(&d[1..], e, o);
        if bad { m.issue('e', &format!("Frame {}: κείμενο UTF-16 χωρίς σωστό BOM", id)); }
        let mut s = s.split('\0').filter(|x| !x.is_empty()).collect::<Vec<_>>().join("/").trim().to_string();
        let mut k = id.to_string();
        if id == "TDRC" { k = "TYER".into(); s = s.chars().take(4).collect(); }
        if s.is_empty() { m.issue('w', &format!("Κενό frame {} (αφαιρείται)", id)); return; }
        if !VALID.contains(&k.as_str()) { m.drop.push(id.to_string()); return; }
        if m.has(&k) { m.issue('w', &format!("Διπλό frame {} (κρατιέται το πρώτο)", k)); return; }
        m.f.push((k, s));
        return;
    }
    match id {
        "TXXX" => {
            let (a, p) = cut(d, 1, e);
            let n = txt(a, e, o).0;
            let v = txt(&d[p..], e, o).0.trim().to_string();
            if v.is_empty() { m.issue('w', &format!("Κενό TXXX «{}» (αφαιρείται)", n)); return; }
            m.tx.push((n, v));
        }
        "COMM" | "USLT" => {
            if d.len() < 5 { return; }
            let mut lang = latin1(&d[1..4]);
            let (a, p) = cut(d, 4, e);
            let t = txt(&d[p..], e, o).0.trim().to_string();
            if t.is_empty() { m.issue('w', &format!("Κενό {} (αφαιρείται)", id)); return; }
            if lang.len() != 3 || !lang.chars().all(|c| c.is_ascii_alphabetic()) { lang = "eng".into(); m.issue('w', &format!("Άκυρος κωδικός γλώσσας στο {}", id)); }
            let row = (lang, txt(a, e, o).0, t);
            if id == "COMM" { m.cm.push(row) } else { m.ly.push(row) }
        }
        "APIC" => {
            let lim = d.len().saturating_sub(4).min(600);
            let mut i = 1;
            while i < lim {
                if (d[i] == 255 && d[i + 1] == 216 && d[i + 2] == 255) || (d[i] == 137 && d[i + 1] == 80 && d[i + 2] == 78 && d[i + 3] == 71) { break; }
                i += 1;
            }
            if i >= lim { m.issue('e', "Εξώφυλλο χωρίς έγκυρη εικόνα (αφαιρείται)"); return; }
            let hd = &d[1..i];
            let mut z = 0;
            while z < hd.len() && hd[z] != 0 { z += 1; }
            if v2 { z = 2; }
            let dsc_len = hd.len().saturating_sub(z + 2);
            if (e == 1 || e == 2) && dsc_len % 2 == 1 {
                m.issue('e', "Εξώφυλλο: η περιγραφή έχει άκυρη κωδικοποίηση UTF-16 («Incorrect BOM»), συνήθης αιτία που δεν γράφονται tags");
            }
            m.ap.push(Pic { typ: *hd.get(z + 1).unwrap_or(&3), data: d[i..].to_vec(), mime: if d[i] == 255 { "image/jpeg" } else { "image/png" } });
        }
        "POPM" | "PCNT" | "UFID" => m.raw.push((id.to_string(), d.to_vec())),
        _ if id.len() == 4 && ((id.starts_with('W') && id != "WXXX") || o.keep_other) => m.raw.push((id.to_string(), d.to_vec())),
        _ => m.drop.push(id.to_string()),
    }
}

fn parse_frames(body: &[u8], ver: u8, m: &mut M, o: &Opts) {
    let (hl, il) = if ver == 2 { (6, 3) } else { (10, 4) };
    let mut p = 0;
    while p + hl <= body.len() {
        if body[p] == 0 { break; }
        let id = latin1(&body[p..p + il]);
        let (mut sz, fl);
        if ver == 2 { sz = (body[p + 3] as usize) << 16 | (body[p + 4] as usize) << 8 | body[p + 5] as usize; fl = 0; }
        else {
            sz = if ver == 4 { ss(&body[p + 4..]) } else { be32(&body[p + 4..]) };
            if ver == 4 && ((body[p + 4] | body[p + 5] | body[p + 6] | body[p + 7]) & 128) != 0 { sz = be32(&body[p + 4..]); }
            fl = body[p + 9];
        }
        if !id.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) { m.issue('e', "Άκυρο όνομα frame μέσα στο tag (το υπόλοιπο tag αγνοείται)"); break; }
        if sz == 0 || p + hl + sz > body.len() { m.issue('e', &format!("Το frame {} έχει λάθος μέγεθος (το υπόλοιπο tag αγνοείται)", id)); break; }
        let mut d = body[p + hl..p + hl + sz].to_vec();
        p += hl + sz;
        if ver == 4 {
            if fl & 2 != 0 { d = unsync(&d); }
            if fl & 1 != 0 && d.len() >= 4 { d.drain(..4); }
        }
        let id = if ver == 2 { m2(&id) } else { id };
        if d.is_empty() { continue; }
        let s = if d.len() >= 2 { summarize(&id, &d, o) } else { String::new() };
        m.rep.frames.push((id.clone(), sz, s));
        if d.len() < 2 { continue; }
        absorb(m, &id, &d, o, ver == 2);
    }
}

// ---------- MPEG ----------
struct Hdr { len: usize, m1: bool, mono: bool, bi: u8, sr: u32, spf: u32 }
const B1: [[u32; 14]; 3] = [
    [32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
    [32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
    [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
];
const B2: [[u32; 14]; 2] = [
    [32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256],
    [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];
fn hdr(b: &[u8], i: usize) -> Option<Hdr> {
    if i + 4 > b.len() || b[i] != 255 || (b[i + 1] & 224) != 224 { return None; }
    let v = (b[i + 1] >> 3) & 3;
    let l = (b[i + 1] >> 1) & 3;
    let bi = b[i + 2] >> 4;
    let si = ((b[i + 2] >> 2) & 3) as usize;
    let pad = ((b[i + 2] >> 1) & 1) as u32;
    if v == 1 || l == 0 || bi == 0 || bi == 15 || si == 3 { return None; }
    let ix = (3 - l) as usize;
    let m1 = v == 3;
    let br = 1000 * if m1 { B1[ix][bi as usize - 1] } else { B2[if ix > 0 { 1 } else { 0 }][bi as usize - 1] };
    let sr = [44100u32, 48000, 32000][si] / if m1 { 1 } else if v == 2 { 2 } else { 4 };
    let len = if ix == 0 { (12 * br / sr + pad) * 4 } else { (if ix == 2 && !m1 { 72 } else { 144 }) * br / sr + pad };
    let spf = if ix == 0 { 384 } else if ix == 1 || m1 { 1152 } else { 576 };
    Some(Hdr { len: len as usize, m1, mono: (b[i + 3] >> 6) == 3, bi, sr, spf })
}
fn sync(b: &[u8], s: usize) -> Option<usize> {
    let mut i = s;
    while i + 4 < b.len() {
        if b[i] == 255 && (b[i + 1] & 224) == 224 {
            let (mut q, mut k) = (i, 0);
            while k < 3 { match hdr(b, q) { Some(h) if q + h.len <= b.len() => { q += h.len; k += 1; } _ => break } }
            if k == 3 || (k > 0 && q == b.len()) { return Some(i); }
        }
        i += 1;
    }
    None
}
fn side(h: &Hdr) -> usize { 4 + if h.m1 { if h.mono { 17 } else { 32 } } else if h.mono { 9 } else { 17 } }
fn tag_marker(b: &[u8]) -> bool {
    [&b"TAG"[..], b"APETAGEX", b"LYRICSBEGIN", b"ID3"].iter().any(|m| b.starts_with(m))
}

struct Audio { runs: Vec<(usize, usize)>, start: usize, n: usize, vbr: bool, secs: f64 }

/// Αναλύει το αρχείο. None όταν δεν είναι MP3.
fn analyze(data: &[u8], o: &Opts) -> (M, Option<Audio>) {
    let mut m = M::default();
    let (mut p, mut n, mut v0) = (0usize, 0, 0u8);
    while data.len() > p + 10 && &data[p..p + 3] == b"ID3" && data[p + 3] > 1 && data[p + 3] < 5 && (data[p + 6] | data[p + 7] | data[p + 8] | data[p + 9]) < 128 {
        let ver = data[p + 3];
        let fl = data[p + 5];
        let end = p + 10 + ss(&data[p + 6..]);
        let mut body: Vec<u8> = data[p + 10..end.min(data.len())].to_vec();
        if end > data.len() { m.issue('e', "Το μέγεθος του ID3 tag ξεπερνά το αρχείο"); }
        if fl & 128 != 0 { body = unsync(&body); }
        if fl & 64 != 0 && ver > 2 && body.len() > 4 {
            let es = if ver == 3 { be32(&body) + 4 } else { ss(&body) };
            body.drain(..es.min(body.len()));
        }
        if n == 0 { v0 = ver; }
        n += 1;
        parse_frames(&body, ver, &mut m, o);
        p = end + if ver == 4 && fl & 16 != 0 { 10 } else { 0 };
        while p < data.len() && data[p] == 0 { p += 1; }
    }
    if n == 0 { m.issue('i', "Δεν υπάρχει ID3v2 tag (θα δημιουργηθεί νέο)"); }
    if n > 1 { m.issue('w', &format!("{} διαδοχικά ID3 tags (συγχωνεύονται σε ένα)", n)); }
    if v0 == 2 { m.issue('i', "Παλιά έκδοση ID3v2.2 (μετατρέπεται)"); }
    let q = match sync(data, p.min(data.len())) {
        Some(q) => q,
        None => {
            let why = if data.starts_with(b"fLaC") { "είναι FLAC με κατάληξη .mp3" }
                else if data.starts_with(b"RIFF") { "είναι WAV με κατάληξη .mp3" }
                else if data.starts_with(b"OggS") { "είναι Ogg με κατάληξη .mp3" }
                else if data.len() > 8 && &data[4..8] == b"ftyp" { "είναι M4A/AAC με κατάληξη .mp3" }
                else if data.is_empty() { "το αρχείο είναι κενό" } else { "δεν βρέθηκαν έγκυρα frames MP3" };
            m.issue('e', &format!("Δεν επισκευάζεται: {}", why));
            m.rep.bad = true;
            return (m, None);
        }
    };
    let junk = data[p.min(q)..q].iter().filter(|&&x| x != 0).count();
    if junk > 0 { m.issue('w', &format!("{} bytes άχρηστων δεδομένων ανάμεσα στο tag και στον ήχο (αφαιρούνται)", junk)); }
    let (mut a, mut rs, mut nf, mut gaps) = (q, q, 0usize, 0usize);
    let (mut bi0, mut vbr, mut secs) = (None, false, 0f64);
    let mut runs = vec![];
    while a < data.len() {
        if let Some(h) = hdr(data, a) {
            if a + h.len <= data.len() {
                match bi0 { None => bi0 = Some(h.bi), Some(x) if x != h.bi => vbr = true, _ => {} }
                secs += h.spf as f64 / h.sr as f64;
                a += h.len; nf += 1;
                continue;
            }
        }
        if tag_marker(&data[a..]) { break; }
        match sync(data, a + 1) {
            None => break,
            Some(z) => { gaps += 1; runs.push((rs, a)); a = z; rs = z; }
        }
    }
    runs.push((rs, a));
    if gaps > 0 { m.issue('w', &format!("{} σημεία με κατεστραμμένα frames ήχου (αφαιρούνται με την επιλογή «κατεστραμμένα τμήματα»)", gaps)); }
    let t = data.len() - a;
    if t > 0 {
        let msg = if t == 128 && data[a..].starts_with(b"TAG") { "ID3v1 tag στο τέλος του αρχείου".to_string() }
            else if data[a..].starts_with(b"APETAGEX") { "APE tag στο τέλος του αρχείου".to_string() }
            else { format!("{} bytes tag ή περιττών/ελλιπών δεδομένων στο τέλος", t) };
        m.issue('w', &msg);
        if t == 128 && data[a..].starts_with(b"TAG") {
            let g = |x: usize, y: usize| latin1(&data[a + x..a + y]).split('\0').next().unwrap_or("").trim().to_string();
            let row = format!("Τίτλος: {} | Καλλιτέχνης: {} | Άλμπουμ: {} | Έτος: {}", g(3, 33), g(33, 63), g(63, 93), g(93, 97));
            m.rep.frames.push(("ID3v1".into(), 128, row));
        }
    }
    // Xing/Info
    let first = hdr(data, q);
    let mut has_x = false;
    if let Some(h) = &first {
        let off = q + side(h);
        let tg = data.get(off..off + 4).unwrap_or(&[]);
        let vb = data.get(q + 36..q + 40).unwrap_or(&[]);
        has_x = tg == b"Xing" || tg == b"Info" || vb == b"VBRI";
        if (tg == b"Xing" || tg == b"Info") && data.len() >= off + 12 {
            let fl = be32(&data[off + 4..]);
            if fl & 1 != 0 && be32(&data[off + 8..]) != nf.saturating_sub(1) {
                m.issue('w', "Λάθος αριθμός frames στο Xing/Info header (διορθώνεται)");
            }
        }
    }
    if !has_x { m.issue('i', "Δεν υπάρχει Xing/Info header, η διάρκεια εκτιμάται από το bitrate (προστίθεται)"); }
    let s = secs as u64;
    m.issue('i', &format!("Ήχος: {} frames, {}:{:02}, {}", nf, s / 60, s % 60, if vbr { "VBR" } else { "CBR" }));
    if !m.drop.is_empty() {
        let mut u = m.drop.clone(); u.sort(); u.dedup();
        let msg = format!("Αφαιρούνται frames που δεν χρειάζονται: {}", u.join(", "));
        m.issue('i', &msg);
    }
    (m, Some(Audio { runs, start: q, n: nf, vbr, secs }))
}

// ---------- εγγραφή ----------
fn pick(strs: &[&str], v4: bool) -> u8 { if strs.iter().all(|s| s.is_ascii()) { 0 } else if v4 { 3 } else { 1 } }
fn es(e: u8, s: &str) -> Vec<u8> {
    match e {
        0 => s.chars().map(|c| c as u8).collect(),
        3 => s.as_bytes().to_vec(),
        _ => {
            if s.is_empty() { return vec![]; }
            let mut v = vec![255, 254];
            for u in s.encode_utf16() { v.extend_from_slice(&u.to_le_bytes()); }
            v
        }
    }
}
fn term(e: u8) -> &'static [u8] { if e == 1 { &[0, 0] } else { &[0] } }
fn frame(id: &str, body: &[u8], v4: bool) -> Vec<u8> {
    let n = body.len();
    let mut v = id.as_bytes().to_vec();
    if v4 { v.extend_from_slice(&[(n >> 21) as u8 & 127, (n >> 14) as u8 & 127, (n >> 7) as u8 & 127, n as u8 & 127]); }
    else { v.extend_from_slice(&(n as u32).to_be_bytes()); }
    v.extend_from_slice(&[0, 0]);
    v.extend_from_slice(body);
    v
}
fn build_tag(m: &M, v4: bool) -> Vec<u8> {
    let mut out: Vec<u8> = vec![];
    for (k, v) in &m.f {
        if v.trim().is_empty() { continue; }
        let e = pick(&[v], v4);
        let mut b = vec![e]; b.extend(es(e, v));
        out.extend(frame(if v4 && k == "TYER" { "TDRC" } else { k }, &b, v4));
    }
    for (d, v) in &m.tx {
        let e = pick(&[d, v], v4);
        let mut b = vec![e]; b.extend(es(e, d)); b.extend_from_slice(term(e)); b.extend(es(e, v));
        out.extend(frame("TXXX", &b, v4));
    }
    for (id, list) in [("COMM", &m.cm), ("USLT", &m.ly)] {
        for (lang, d, t) in list {
            if t.trim().is_empty() { continue; }
            let e = pick(&[d, t], v4);
            let mut b = vec![e]; b.extend_from_slice(lang.as_bytes()); b.extend(es(e, d)); b.extend_from_slice(term(e)); b.extend(es(e, t));
            out.extend(frame(id, &b, v4));
        }
    }
    for a in &m.ap {
        let mut b = vec![0u8]; b.extend_from_slice(a.mime.as_bytes()); b.extend_from_slice(&[0, a.typ, 0]); b.extend_from_slice(&a.data);
        out.extend(frame("APIC", &b, v4));
    }
    for (id, d) in &m.raw { out.extend(frame(id, d, v4)); }
    out.extend(std::iter::repeat(0u8).take(1024));
    let n = out.len();
    let mut tag = vec![b'I', b'D', b'3', if v4 { 4 } else { 3 }, 0, 0, (n >> 21) as u8 & 127, (n >> 14) as u8 & 127, (n >> 7) as u8 & 127, n as u8 & 127];
    tag.extend(out);
    tag
}

fn from_name(m: &mut M, name: &str) {
    let stem = name.rsplit_once('.').map(|x| x.0).unwrap_or(name);
    let stem = stem.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-' || c == ' ').trim();
    let (artist, title) = match stem.split_once(" - ") { Some((a, t)) => (Some(a.trim()), t.trim()), None => (None, stem) };
    if !m.has("TIT2") && !title.is_empty() { m.f.push(("TIT2".into(), title.into())); }
    if let Some(a) = artist { if !m.has("TPE1") && !a.is_empty() { m.f.push(("TPE1".into(), a.into())); } }
}

/// Αναλύει και (αν make=true) επιστρέφει το επισκευασμένο αρχείο.
pub fn process(data: &[u8], name: &str, o: &Opts, make: bool) -> (Report, Option<Vec<u8>>) {
    let (mut m, au) = analyze(data, o);
    let au = match au { Some(a) => a, None => return (m.rep, None) };
    if !make { return (m.rep, None); }
    if o.from_name { from_name(&mut m, name); }
    let last = au.runs.last().map(|r| r.1).unwrap_or(au.start);
    let mut v: Vec<u8> = Vec::with_capacity(data.len());
    if o.fix_gaps { for &(s, e) in &au.runs { v.extend_from_slice(&data[s..e]); } } else { v.extend_from_slice(&data[au.start..last]); }
    if !o.trim { v.extend_from_slice(&data[last..]); }
    if o.xing {
        if let Some(h) = hdr(&v, 0) {
            let off = side(&h);
            let tg = v.get(off..off + 4).unwrap_or(&[]).to_vec();
            if (tg == b"Xing" || tg == b"Info") && v.len() >= off + 12 {
                let fl = be32(&v[off + 4..]);
                let mut pos = off + 8;
                if fl & 1 != 0 { let n = (au.n.saturating_sub(1)) as u32; v[pos..pos + 4].copy_from_slice(&n.to_be_bytes()); pos += 4; }
                if fl & 2 != 0 && pos + 4 <= v.len() { let n = v.len() as u32; v[pos..pos + 4].copy_from_slice(&n.to_be_bytes()); }
            } else if v.get(36..40) != Some(&b"VBRI"[..]) && h.len >= off + 16 && v.len() >= h.len {
                let mut x = vec![0u8; h.len];
                x[..4].copy_from_slice(&v[..4]);
                x[1] |= 1; // χωρίς CRC
                x[off..off + 4].copy_from_slice(if au.vbr { b"Xing" } else { b"Info" });
                x[off + 4..off + 8].copy_from_slice(&3u32.to_be_bytes());
                x[off + 8..off + 12].copy_from_slice(&(au.n as u32).to_be_bytes());
                x[off + 12..off + 16].copy_from_slice(&((h.len + v.len()) as u32).to_be_bytes());
                x.extend_from_slice(&v);
                v = x;
            }
        }
    }
    let _ = au.secs;
    let mut out = build_tag(&m, o.v4);
    out.extend_from_slice(&v);
    (m.rep, Some(out))
}
