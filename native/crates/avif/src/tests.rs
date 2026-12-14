use super::*;

/// A `w × h` picture whose pixel (x, y) is [x, y, 0, 255].
fn numbered(w: u32, h: u32) -> Picture {
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            rgba.extend_from_slice(&[x as u8, y as u8, 0, 255]);
        }
    }
    Picture { width: w, height: h, rgba }
}

fn at(p: &Picture, x: u32, y: u32) -> (u8, u8) {
    let i = ((y * p.width + x) * 4) as usize;
    (p.rgba[i], p.rgba[i + 1])
}

#[test]
fn irot_turns_the_picture_anticlockwise() {
    let p = numbered(3, 2);
    // 90° anticlockwise: the top-right corner comes to the top left.
    let r = rotate(&p, 90);
    assert_eq!((r.width, r.height), (2, 3));
    assert_eq!(at(&r, 0, 0), (2, 0));
    assert_eq!(at(&r, 1, 0), (2, 1));
    assert_eq!(at(&r, 0, 2), (0, 0));
    let r = rotate(&p, 180);
    assert_eq!((r.width, r.height), (3, 2));
    assert_eq!(at(&r, 0, 0), (2, 1));
    // 270°: the bottom-left corner comes to the top left.
    let r = rotate(&p, 270);
    assert_eq!((r.width, r.height), (2, 3));
    assert_eq!(at(&r, 0, 0), (0, 1));
    assert_eq!(at(&r, 1, 2), (2, 0));
    assert_eq!(rotate(&p, 0), p);
}

#[test]
fn imir_axis_0_exchanges_top_and_bottom_and_axis_1_left_and_right() {
    let p = numbered(3, 2);
    let f = flip(&p, 0);
    assert_eq!((at(&f, 0, 0), at(&f, 2, 1)), ((0, 1), (2, 0)));
    let f = flip(&p, 1);
    assert_eq!((at(&f, 0, 0), at(&f, 2, 1)), ((2, 0), (0, 1)));
}

fn clap(w: (u32, u32), h: (u32, u32), x: (i32, u32), y: (i32, u32)) -> CleanAperture {
    CleanAperture {
        width_n: w.0,
        width_d: w.1,
        height_n: h.0,
        height_d: h.1,
        horiz_off_n: x.0,
        horiz_off_d: x.1,
        vert_off_n: y.0,
        vert_off_d: y.1,
    }
}

#[test]
fn clap_crops_a_whole_pixel_rectangle_around_the_offset_centre() {
    // Centred: (10 - 6) / 2 = 2, (8 - 4) / 2 = 2.
    assert_eq!(crop_rect(&clap((6, 1), (4, 1), (0, 1), (0, 1)), 10, 8), Some((2, 2, 6, 4)));
    // Moved 2 left and 1 down (offsets of the centre, as fractions).
    assert_eq!(crop_rect(&clap((12, 2), (4, 1), (-4, 2), (1, 1)), 10, 8), Some((0, 3, 6, 4)));
    // Half a pixel off, larger than the picture, a zero denominator: left alone.
    assert_eq!(crop_rect(&clap((5, 1), (4, 1), (0, 1), (0, 1)), 10, 8), None);
    assert_eq!(crop_rect(&clap((12, 1), (4, 1), (0, 1), (0, 1)), 10, 8), None);
    assert_eq!(crop_rect(&clap((6, 0), (4, 1), (0, 1), (0, 1)), 10, 8), None);
    assert_eq!(crop_rect(&clap((6, 1), (4, 1), (-3, 1), (0, 1)), 10, 8), None);
    let c = crop(&numbered(10, 8), 2, 3, 6, 4);
    assert_eq!((c.width, c.height, at(&c, 0, 0), at(&c, 5, 3)), (6, 4, (2, 3), (7, 6)));
}

#[test]
fn grid_tiles_are_put_together_row_by_row_and_cut_to_the_grid() {
    let tile = |v: u8| Picture { width: 4, height: 3, rgba: [v, v, v, 255].repeat(12) };
    let tiles = [tile(10), tile(20), tile(30), tile(40)];
    let p = assemble(&tiles, 2, 2, 7, 5).unwrap();
    assert_eq!((p.width, p.height), (7, 5));
    assert_eq!((at(&p, 0, 0).0, at(&p, 4, 0).0, at(&p, 0, 3).0, at(&p, 6, 4).0), (10, 20, 30, 40));
    let p = assemble(&tiles, 2, 2, 0, 0).unwrap();
    assert_eq!((p.width, p.height), (8, 6));
    let odd = [tile(1), Picture { width: 2, height: 3, rgba: vec![0; 24] }];
    assert!(assemble(&odd, 1, 2, 0, 0).is_err());
}

#[test]
fn anything_else_is_refused_without_a_panic() {
    assert!(matches!(decode(b""), Err(Error::Container(_))));
    assert!(matches!(decode(b"\x89PNG\r\n\x1a\nnot an avif"), Err(Error::Container(_))));
    let real = include_bytes!("../tests/fixtures/gradient-8bit-420.avif");
    for cut in [12, 40, real.len() / 2, real.len() - 20] {
        assert!(decode(&real[..cut]).is_err(), "{cut} bytes decoded");
    }
    // The picture's data damaged: an error or some picture, never a panic.
    let mut damaged = real.to_vec();
    let n = damaged.len();
    for b in &mut damaged[n - 200..n - 100] {
        *b ^= 0x5a;
    }
    let _ = decode(&damaged);
    assert!(is_avif(real) && !is_avif(b"\x89PNG\r\n\x1a\n") && !is_avif(b""));
}
