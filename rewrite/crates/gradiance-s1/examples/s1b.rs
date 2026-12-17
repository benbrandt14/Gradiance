#[path = "s1b/fb.rs"] mod fb;
#[path = "s1b/q1.rs"] mod q1;
#[path = "s1b/q2.rs"] mod q2;
#[path = "s1b/q3.rs"] mod q3;
#[path = "s1b/q4.rs"] mod q4;
#[path = "s1b/q5.rs"] mod q5;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let which = a.get(1).map(|s| s.as_str()).unwrap_or("all");
    let all = which == "all";
    if which == "q1" || all { print!("{}", q1::run()); }
    if which == "q2" || all { print!("{}", q2::run()); }
    if which == "q3" || all { print!("{}", q3::run()); }
    if which == "q4" || all { print!("{}", q4::run()); }
    if which == "q5" || all { print!("{}", q5::run()); }
}
