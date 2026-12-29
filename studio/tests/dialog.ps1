# 승인을 묻는 창을 사람 대신 보고 누른다 (tests/window.mjs 가 부른다). 창의 글은 JSON 으로 낸다.
#
# 이 시험이 되는 것이 곧 확인 창의 한계다: 같은 사용자로 도는 프로그램은 창을 대신 누를 수 있다 (docs/SECURITY_MODEL.md).
param([int]$Target, [string]$What, [string]$Pictures, [string]$Name = '4-확인-창')
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System; using System.Text; using System.Drawing; using System.Runtime.InteropServices;
public static class D {
  delegate bool E(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] struct R { public int a, b, c, d; }
  [DllImport("user32.dll")] static extern bool EnumWindows(E e, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, StringBuilder l);
  [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr h, int id);
  [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint c);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  public static IntPtr Find(uint pid) {
    IntPtr f = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      var c = new StringBuilder(99); GetClassName(h, c, 99); var t = new StringBuilder(99); GetWindowText(h, t, 99);
      if (p == pid && c.ToString() == "#32770" && t.ToString().StartsWith("Moru Studio")) { f = h; return false; }
      return true; }, IntPtr.Zero);
    return f;
  }
  public static string Text(IntPtr d, int id) { var h = GetDlgItem(d, id); var s = new StringBuilder(1 << 20); SendMessage(h, 0xD, (IntPtr)s.Capacity, s); return s.ToString(); }
  public static bool On(IntPtr d, int id) { return IsWindowEnabled(GetDlgItem(d, id)); }
  public static bool Marked(IntPtr d, int id) { return (int)SendMessage(GetDlgItem(d, id), 0xF0, IntPtr.Zero, IntPtr.Zero) == 1; }
  // 창에 걸린 그림에 보이는 색들 (많은 것부터)
  public static string Picture(IntPtr d, int id) {
    var at = GetDlgItem(d, id); if (at == IntPtr.Zero) return "";
    R r, o; GetWindowRect(at, out r); GetWindowRect(d, out o);
    using (var b = new Bitmap(o.c - o.a, o.d - o.b)) {
      using (var g = Graphics.FromImage(b)) { var dc = g.GetHdc(); PrintWindow(d, dc, 2); g.ReleaseHdc(dc); }
      var n = new System.Collections.Generic.Dictionary<int, int>();
      for (int y = r.b - o.b; y < r.d - o.b; y += 2) for (int x = r.a - o.a; x < r.c - o.a; x += 2) { int c = b.GetPixel(x, y).ToArgb() & 0xffffff; int k; n.TryGetValue(c, out k); n[c] = k + 1; }
      var all = new System.Collections.Generic.List<int>(n.Keys); all.Sort((p, q) => n[q] - n[p]);
      return string.Join(",", all.GetRange(0, Math.Min(12, all.Count)).ConvertAll(c => c.ToString("x6")).ToArray());
    }
  }
  public static bool OwnerOff(IntPtr d) { return !IsWindowEnabled(GetWindow(d, 4)); }
  public static void Click(IntPtr d, int id) { PostMessage(GetDlgItem(d, id), 0xF5, IntPtr.Zero, IntPtr.Zero); }
  public static void Key(IntPtr d, int id, int vk) { PostMessage(GetDlgItem(d, id), 0x100, (IntPtr)vk, IntPtr.Zero); }
  public static void Shot(IntPtr h, string to) {
    R r; GetWindowRect(h, out r);
    using (var b = new Bitmap(r.c - r.a, r.d - r.b)) { using (var g = Graphics.FromImage(b)) { var dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc); } b.Save(to); }
  }
}
'@
function Wait-Until($what, $ok) { for ($i = 0; $i -lt 200; $i++) { if (& $ok) { return }; Start-Sleep -Milliseconds 50 }; throw "$what" }
$d = [IntPtr]::Zero
Wait-Until '승인을 묻는 창이 뜨지 않음' { $script:d = [D]::Find($Target); $d -ne [IntPtr]::Zero }
Wait-Until '창에 글이 없음' { [D]::Text($d, 101).Length -gt 0 }
$HEAD, $BODY, $AGREE, $YES, $NO = 100, 101, 102, 103, 2
if ($What -eq 'see') {
  if ($Pictures) { Start-Sleep -Milliseconds 200; [D]::Shot($d, (Join-Path $Pictures "$Name.png")) }
  @{ head = [D]::Text($d, $HEAD); body = [D]::Text($d, $BODY); yes = [D]::On($d, $YES); agreed = [D]::Marked($d, $AGREE); over = [D]::OwnerOff($d); names = [D]::Text($d, 104); colors = [D]::Picture($d, 105) } | ConvertTo-Json -Compress
  exit 0
}
if ($What -eq 'no') { [D]::Click($d, $NO) }
if ($What -eq 'enter') { [D]::Key($d, $BODY, 13) }
if ($What -eq 'yes') {
  [D]::Click($d, $AGREE)
  Wait-Until '표시해도 승인이 눌리지 않음' { [D]::On($d, $YES) }
  [D]::Click($d, $YES)
}
Wait-Until '창이 닫히지 않음' { -not [D]::IsWindow($d) }
'{}'
