use super::*;
use crate::image::encode;
use crate::test_rng::Rng;

fn find(objects: &[String], start: usize, skip: usize, rng: &mut Rng) -> Option<Found> {
    const STREAMS: usize = 7;
    let mut streams = vec![(String::new(), String::new(), 0); STREAMS];
    let mut places = vec![Place::Nowhere];
    for (i, object) in objects.iter().enumerate() {
        let to = rng.below(STREAMS);
        let (front, rest, count) = &mut streams[to];
        *front += &format!("{} {} ", i + 1, rest.len());
        *rest += object;
        rest.push(' ');
        *count += 1;
        places.push(Place::In((1 + objects.len() + to) as u32));
    }
    let mut data = b"%PDF-1.5 ".to_vec();
    for (i, (front, rest, count)) in streams.into_iter().enumerate() {
        places.push(if count == 0 {
            Place::Nowhere
        } else {
            Place::At(data.len())
        });
        let (first, number) = (front.len(), 1 + objects.len() + i);
        let mut body = (front + &rest).into_bytes();
        let mut filter = "";
        if i % 2 == 0 {
            body = encode::zlib(&body, 5000, rng);
            filter = ["/Filter/FlateDecode", "/Filter [ /FlateDecode ]"][i / 2 % 2];
        }
        data.extend(format!("{number} 0 obj\n<</Type /ObjStm {filter}/N {count}/First {first} /Length {}>>\nstream\r\n", body.len()).bytes());
        data.extend(body);
        data.extend(b"\nendstream\nendobj\n");
    }
    File {
        data: &data,
        objects: places.len(),
        place: |i| places[i],
    }
    .find_page(start as u32, skip as u32)
}

struct Sample {
    objects: Vec<String>,
    pages: Vec<Found>,
}

impl Sample {
    fn grow(
        &mut self,
        rng: &mut Rng,
        parent: usize,
        depth: usize,
        holders: [u32; 4],
    ) -> (usize, usize) {
        self.objects.push(String::new());
        let own = self.objects.len();
        let mut keys = String::from(" ");
        let mut below = holders;
        for (i, (key, value)) in [
            "MediaBox [0 0 9 (a\\)>>) ]",
            "CropBox[0 0 1 1]",
            "Rotate 90",
            "Resources<</A<</Kids[1 0 R]>>>>",
        ]
        .iter()
        .enumerate()
        .map(|(i, s)| (i, s.split_at(s.find([' ', '[', '<']).unwrap())))
        {
            if rng.below(6) == 0 {
                keys += &format!("/{key}{value}");
                below[i] = own as u32;
            }
        }
        let (mut kids, mut count) = (String::new(), 0);
        for i in 0..1 + rng.below(4) {
            let kid = if depth > 0 && rng.below(2) == 0 {
                let (kid, more) = self.grow(rng, own, depth - 1, below);
                count += more;
                kid
            } else {
                count += 1;
                self.objects.push(format!(
                    "<</Parent {own} 0 R/Contents 7 0 R/Type/Page/A true>>"
                ));
                self.pages.push(Found {
                    page: self.objects.len() as u32,
                    parent: own as u32,
                    index: i,
                    holders: below,
                });
                self.objects.len()
            };
            kids += &format!(" {kid} 0 R");
        }
        let up = if parent > 0 {
            format!("/Parent {parent} 0 R")
        } else {
            String::new()
        };
        self.objects[own - 1] =
            format!("<< /Kids [{kids} ] {keys}{up} /Count {count} /Type /Pages >>");
        (own, count)
    }
}

#[test]
fn every_page_of_random_trees_is_found() {
    let mut rng = Rng::new(5);
    for _ in 0..30 {
        let mut tree = Sample {
            objects: vec!["(no node)".into()],
            pages: Vec::new(),
        };
        let (root, count) = tree.grow(&mut rng, 0, 7, [0; 4]);
        assert_eq!(count, tree.pages.len());
        for (i, page) in tree.pages.iter().enumerate() {
            assert_eq!(find(&tree.objects, root, i, &mut rng).as_ref(), Some(page));
        }
        assert_eq!(find(&tree.objects, root, count, &mut rng), None);
    }
}

#[test]
fn pages_far_down_are_found() {
    const DEPTH: usize = 3 * SHORT;
    let mut rng = Rng::new(9);
    let page_first: Vec<bool> = (0..DEPTH).map(|_| rng.below(2) == 0).collect();
    let sized: Vec<bool> = (0..DEPTH)
        .map(|i| i == 0 || rng.below(DEPTH / 40) == 0)
        .collect();
    let node = |i: usize| 2 * i + 1;
    let mut objects = Vec::new();
    for i in 0..DEPTH {
        let next = if i + 1 < DEPTH {
            node(i + 1)
        } else {
            node(i) + 2
        };
        let kids = if page_first[i] {
            [node(i) + 1, next]
        } else {
            [next, node(i) + 1]
        };
        let mut keys = if i > 0 {
            format!("/Parent {} 0 R", node(i - 1))
        } else {
            String::new()
        };
        if sized[i] {
            keys += "/MediaBox[0 0 9 9]";
        }
        objects.push(format!(
            "<</Type/Pages/Kids[{} 0 R {} 0 R]/Count {}{keys}>>",
            kids[0],
            kids[1],
            DEPTH - i + 1
        ));
        objects.push(format!("<</Type/Page/Parent {} 0 R>>", node(i)));
    }
    objects.push(format!("<</Type/Page/Parent {} 0 R>>", node(DEPTH - 1)));
    let mut depths = vec![DEPTH - 1, SHORT, SHORT - 1, 0];
    depths.extend((0..8).map(|_| rng.below(DEPTH)));
    for depth in depths {
        let mut skip = page_first[..depth].iter().filter(|first| **first).count();
        if !page_first[depth] {
            skip += DEPTH - depth;
        }
        let holder = node((0..=depth).rev().find(|i| sized[*i]).unwrap()) as u32;
        let expected = Found {
            page: node(depth) as u32 + 1,
            parent: node(depth) as u32,
            index: usize::from(!page_first[depth]),
            holders: [holder, 0, 0, 0],
        };
        assert_eq!(find(&objects, 1, skip, &mut rng), Some(expected), "{depth}");
    }
}

#[test]
fn odd_trees_are_left_to_the_reader() {
    let page = "<</Type/Page/Parent 1 0 R>>";
    let find = |objects: &[&str]| {
        find(
            &objects.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            1,
            1,
            &mut Rng::new(1),
        )
    };
    let root = "<</Type/Pages/Count 2/Kids[2 0 R 3 0 R]>>";
    assert!(find(&[root, page, page]).is_some());
    for root in [
        "<</Type/Pages/Count 2/Kids 4 0 R>>",
        "<</Type/Pages/Count 2 0 R/Kids[2 0 R 3 0 R]>>",
        "<</Type/Pages/Count 2/Kids[2 0 R null 3 0 R]>>",
        "<</Type/Pages/Count 2/Kids[2 0 R 3 0 R]/MediaBox null>>",
        "<</Type/P#61ges/Count 2/Kids[2 0 R 3 0 R]>>",
        "<</Type/Pages/Count 2/Kids[2 0 R 3 0 R]",
        "[1]",
    ] {
        assert_eq!(find(&[root, page, page]), None, "{root}");
    }
    for other in [
        "<</Type/Page/Parent 2 0 R>>",
        "<</Type/Font/Parent 1 0 R>>",
        "<</Type/Pages/Parent 1 0 R/Kids[3 0 R]/Count 5>>",
        "7",
    ] {
        assert_eq!(find(&[root, page, other]), None, "{other}");
    }
}
