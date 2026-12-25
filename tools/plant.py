# 검증기(src/vc.rs)에 결함을 하나씩 심고 시험이 잡는지 본다. 원본은 건드리지 않고 target/plant 의 사본에서만 작업한다.
# 사용: python tools/plant.py   (프로젝트 폴더에서, 20분쯤 걸린다)
import subprocess,shutil,os,sys
sys.stdout.reconfigure(encoding='utf-8')
src=os.path.dirname(os.path.dirname(os.path.abspath(__file__))); work=os.path.join(src,'target','plant')
plants=[
 ("반복이 count 변화를 잊음","            w.g.cnt[*i] = self.fresh(0, p.pools[*i].cap as i128);","            let _ = i;"),
 ("반복이 원소 필드 변화를 잊음","                            e.f[*f] = self.typed(&p.pools[*pool].fields[*f].1);","                            let _ = f;"),
 ("반복이 kill 을 잊음","                    if m.kills.contains(&e.pool) {","                    if false {"),
 ("별칭 무시: 필드","                    if other.pool == me.pool && (i, j) != (top, *slot) {","                    if false && other.pool == me.pool && (i, j) != (top, *slot) {"),
 ("별칭 무시: kill","                    if other.pool != me.pool {\n                        continue;","                    if other.pool != me.pool || (i, j) != (top, *slot) {\n                        continue;"),
 ("each 규칙: 전역 변화 무시","            if moved && self.dry == 0 {","            if false && moved && self.dry == 0 {"),
 ("each 규칙: spawn 검사 빠짐","                    self.element_ok(&mut a, &el, loc);","                    let _ = &el;"),
 ("한 칸 차이: < 를 <= 로","    l.c += 1;\n    le(l)","    le(l)"),
 ("나눗셈 나머지 상한 오류","leq(a, &add(&bq, &con(b.c - 1), 1))","leq(a, &add(&bq, &con((b.c - 2).max(0)), 1))"),
 ("갈래 합치기에서 값 하나를 잃음","                x.push(same(&out, v));","                x.push(same(&out, &vs[0])); let _ = v;"),
 ("추론한 불변식의 보존을 안 봄","                if self.holds(&t, &f) {\n                    kept.push(c);","                if true || self.holds(&t, &f) {\n                    kept.push(c);"),
 ("action 의 효과를 반복이 잊음","                    self.mods(&d.body.stmts, &d.body.locals, m, true);","                    let _ = d;"),
]
base=open(os.path.join(src,'src/vc.rs'),encoding='utf-8').read()
os.makedirs(work,exist_ok=True)
for d in ['src','assets','template','skill','docs']: shutil.copytree(os.path.join(src,d),os.path.join(work,d),dirs_exist_ok=True)
for f in ['Cargo.toml','Cargo.lock']: shutil.copy(os.path.join(src,f),work)
hit=0
plants=[("(결함 없음)","","")]+plants+[
 ("표: 사각형을 한 칸 넓게","                if to < max {\n                    f.push(lt(&con(to as i128), l));","                if to < max {\n                    f.push(lt(&con(to as i128 + 1), l));"),
 ("합동: 같은 표의 다른 칸도 같다고 봄","lt(&a.2, &b.2), lt(&b.2, &a.2), same","same"),
 ("합동: 몫의 순서를 거꾸로","out.push(or(vec![lt(b, a), leq(p, r)]));","out.push(or(vec![lt(b, a), leq(r, p)]));"),
 ("마지막 갈래 하나를 증명하지 않음","            if !is_false(&c) {\n                let mut x = w.clone();","            if !is_false(&c) && self.out.iter().all(|o| o.rule.is_none()) {\n                let mut x = w.clone();"),
 ("묶을 때 실패를 버림","                    (Status::Proved { .. }, _) | (Status::Unknown(_), Status::Failed) => *x = o,","                    (Status::Unknown(_), Status::Failed) => *x = o,"),
]
for name,a,b in plants:
    n=base.count(a) if a else 1
    if n==0: print('자리 없음:',name); continue
    s=base.replace(a,b) if a else base
    if '추론한' in name: s=s.replace('            for c in &cands {\n                let f = self.cand(&mut h, &entry, c);\n                self.oblige','            for c in cands.iter().take(0) {\n                let f = self.cand(&mut h, &entry, c);\n                self.oblige')
    open(os.path.join(work,'src/vc.rs'),'w',encoding='utf-8',newline='\n').write(s)
    r=subprocess.run(['cargo','test','--release','--','--nocapture','tests::'],cwd=work,capture_output=True,env={**os.environ,'MORU_FUZZ':'2000'})
    out=(r.stdout+r.stderr).decode('utf-8','replace')
    if 'could not compile' in out: print('컴파일 실패:',name, out[-600:]); continue
    failed=[l.split()[1] for l in out.splitlines() if l.startswith('test ') and l.endswith('FAILED')]
    fz=any('never_contradicts' in f for f in failed)
    hit+=bool(failed) and bool(a)
    print(('기준' if not a else '잡음' if failed else '놓침'),name,'| 무작위 시험:', '잡음' if fz else '못 잡음','| 단위 시험:',len([f for f in failed if 'never' not in f]),flush=True)
print(hit,'/',len(plants)-1)
