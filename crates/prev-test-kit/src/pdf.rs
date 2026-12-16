//! Byte-for-byte PDF fixtures for forms, rename and property tests.

/// Object 1 is the catalog. Object references are one-based, in slice order.
pub enum PdfBuilder {
    V1_4,
    V1_7,
}

impl PdfBuilder {
    pub fn assemble(self, objects: &[impl AsRef<[u8]>]) -> Vec<u8> {
        let mut out = match self {
            Self::V1_4 => b"%PDF-1.4\n",
            Self::V1_7 => b"%PDF-1.7\n",
        }
        .to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            out.extend_from_slice(body.as_ref());
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }
}
