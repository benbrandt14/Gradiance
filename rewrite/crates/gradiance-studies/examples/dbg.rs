use gradiance_kinematics::{mech::trace, solve::*};
use gradiance_studies::*;
fn main(){
 for r in [2.49,2.499,2.4999,2.49999,2.499999,2.5,2.500001] { for n in [180usize,36] {
  let z=[0.0,0.0,1.0]; let a=[r,0.0]; let b=dyad(a,3.5,[4.0,0.0],3.0,1.0);
  let Some(b)=b else {println!("{r} no assembly at 0");continue};
  let mut s=System::default(); let tag=|w|Tag{node:0,what:w};
  s.pts=vec![[0.0;3],[4.0,0.0,0.0],[r,0.0,0.0],[b[0],b[1],0.0]]; s.fixed=vec![true,true,false,false];
  for p in 2..4 { s.cons.push((Con::OnPlane{p,o:[0.0;3],n:z},tag("p"))); }
  s.cons.push((Con::Dist{a:0,b:2,len:r},tag("b"))); s.cons.push((Con::Dist{a:2,b:3,len:3.5},tag("b"))); s.cons.push((Con::Dist{a:3,b:1,len:3.0},tag("b")));
  s.cons.push((Con::Crank{c:0,t:2,n:z,u:[1.0,0.0,0.0],theta:0.0},tag("d"))); s.solve(50,1e-12);
  let t=trace(&s,3,n);
  let mut sg=std::collections::BTreeSet::new(); for f in &t.frames { let (a,b,g)=(f[2],f[3],f[1]); sg.insert(((b[0]-a[0])*(g[1]-b[1])-(b[1]-a[1])*(g[0]-b[0]))>=0.0); }
  println!("r={r} samples={n} full_cycle={} dead={} jumps={} frames={} branch_signs_seen={}",t.full_cycle,t.dead.len(),t.jumps.len(),t.frames.len(),sg.len());
 }}
}
