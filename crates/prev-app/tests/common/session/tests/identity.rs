use super::*;

#[test]
fn a_drive_numbered_anew_still_reopens_its_files() {
    let (dir, mut d, window, files) = three_tabs();
    let store = enable(&mut d, dir.path());
    quit(&mut d, window);
    drop(d);
    let record = fs::read_to_string(&store).unwrap();
    let anew: Vec<String> = record
        .lines()
        .map(|line| match line.strip_prefix("dev = ") {
            Some(number) => format!("dev = {}", number.parse::<u64>().unwrap() + 2),
            None => line.to_owned(),
        })
        .collect();
    assert_ne!(anew.join("\n"), record.trim_end());
    fs::write(&store, anew.join("\n")).unwrap();
    replace_on_disk(&files[0], &form_pdf());
    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    let window = owner(&mut d, &files[1]);
    assert_eq!(paths(&d, window), files[1..]);
    select(&mut d, &files[2]);
    let pdf = d.pdf(window).unwrap();
    assert!(pdf.viewer().is_some());
}

#[test]
fn missing_replaced_hard_linked_and_sleeping_entries_reject_substitutes() {
    let (dir, mut d, first, files) = three_tabs();
    let path = enable(&mut d, dir.path());
    let mut group = d.prev.snapshot_window(&d.prev.windows[&first]).unwrap();
    let alias = files[2].with_file_name("another name.pdf");
    fs::hard_link(&files[2], &alias).unwrap();
    let mut duplicate = group.tabs[2].clone();
    duplicate.files[0].path = alias;
    group.tabs.push(duplicate);
    d.prev.session.store.finish(vec![group]).unwrap();
    drop(d);
    fs::rename(&files[0], files[0].with_file_name("moved.pdf")).unwrap();
    replace_on_disk(&files[1], &form_pdf());
    let mut d = launch(&path, vec![]);
    loaded(&mut d);
    let window = owner(&mut d, &files[2]);
    assert_eq!(
        (d.prev.all_docs().len(), paths(&d, window)),
        (1, vec![files[2].clone()])
    );
    assert!(d.pdf(window).unwrap().viewer().is_some());
    assert_eq!(
        d.prev.windows[&window].active_tab().notice,
        Some(prev::fl!("session-file-unavailable"))
    );

    let (dir, mut d, first, files) = three_tabs();
    let path = enable(&mut d, dir.path());
    quit(&mut d, first);
    let mut d = launch(&path, vec![]);
    loaded(&mut d);
    let old_doc = d.prev.tab_showing(&files[0]).unwrap();
    assert!(d.prev.session.sleeping.contains_key(&old_doc));
    replace_on_disk(&files[0], &form_pdf());
    select(&mut d, &files[0]);
    assert!(
        d.prev.tab(old_doc).is_some()
            && d.prev.pdf_mut(old_doc).is_none()
            && d.prev.tab_showing(&files[0]).is_none()
    );
    assert_eq!(fs::read(&files[0]).unwrap(), form_pdf());

    let (dir, mut d, window, files) = three_tabs();
    let store = enable(&mut d, dir.path());
    let mut group = d.prev.snapshot_window(&d.prev.windows[&window]).unwrap();
    let alias = files[0].with_file_name("also the first.pdf");
    fs::hard_link(&files[0], &alias).unwrap();
    let mut selected = group.tabs[0].clone();
    selected.files[0].path = alias;
    group.active = group.tabs.len();
    group.tabs.push(selected);
    d.prev.session.store.finish(vec![group]).unwrap();
    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    let window = owner(&mut d, &files[0]);
    assert_eq!(paths(&d, window), files);
    assert_eq!(d.prev.active(window), d.prev.tab_showing(&files[0]));
}
