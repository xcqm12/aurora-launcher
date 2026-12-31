//! SIGSEGV / SIGBUS 的现场目击者（只在安卓上编）。
//!
//! 为什么要自己装：test15 把 `-XX:ErrorFile` 指到实例目录下可写的 `game/tmp`，两轮确定性崩溃
//! 之后那里**一个 `hs_err_pid*.log` 都没有**，而 HotSpot 自己的 stderr（`restricted method`、
//! `Unsafe::objectFieldOffset`）确实到了 logcat —— 不是磁盘不让写，是这条「Rust 线程里
//! `JNI_CreateJavaVM`」的路径上 HotSpot 的 fatal-error handler 压根没装（怀疑 `set_signal_handlers()`
//! 的 `is_first_thread_in_process()` 闸门）。于是剩下的通道只给出 ART libsigchain 的四帧，
//! 最关键的那一帧是 `#03 pc 00201ba8 (+0)`——**连库名都没有**。这个模块只干一件事：
//! 把「崩在哪颗 .so 的哪个文件偏移」变成 logcat 里读得出的行。
//!
//! 三条硬约束，缺一条就不该装它：
//!
//! 1. **不改行为**。处理完按原处置放行：原来就是 `SIG_DFL` 就恢复默认再主动 `raise(sig)`，
//!    原来是真处理函数就原样调用。进程结局与上一轮完全一致（Zygote 照旧报
//!    `exited due to signal 11`），前端那套「exited due to signal」的判读不用改。
//! 2. **只用 async-signal-safe 的东西**。崩溃点什么都可能是——也可能是持着 loader 锁的 `dlopen`，
//!    所以这里不分配、不加锁、不走 `format!`/`println!`/`dladdr`，只用 `open`/`read`/`close`
//!    加手写 hex 加 `__android_log_write`（libsigchain 自己也是从处理函数里这么打 logcat 的）。
//!    映射信息一律从 `/proc/self/maps` 现读现解析：它比 `dladdr` 多给出**文件内偏移**，
//!    而那一列可以直接喂给 `llvm-addr2line -e <未剥离的 .so>`。
//! 3. **封顶**。HotSpot 的隐式空检查本来就要主动撞 SIGSEGV 再由自己的 handler 兜住，一次启动
//!    可能出现几十次「正常」信号；所以只放行前 `EVENTS_CAP` 次，并用 `IN_HANDLER` 排掉
//!    处理函数自己踩坏指针造成的二次崩溃。

use core::cell::UnsafeCell;
use core::ffi::{c_char, c_int, c_void};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// `ANDROID_LOG_ERROR`，与 libsigchain 那几行同一个优先级，好对齐着看。
const LOG_ERROR: c_int = 6;
const TAG: [u8; 13] = *b"aurora-crash\0";
const MAPS_PATH: [u8; 16] = *b"/proc/self/maps\0";
/// 备用信号栈。崩在栈溢出上时「当前栈」本身就是不可用的，64 KiB 够写完这一轮的输出。
const ALT_STACK_SIZE: usize = 64 * 1024;
/// 一次启动最多留几份现场。见文件头第 3 条。
const EVENTS_CAP: u32 = 8;
/// `signum` 直接当下标，bionic 的有效信号号都 < 32。
const NSIG: usize = 32;
/// 一个装着 JVM + WebView + SDL 的 app 进程有 2–3 千条映射，只留 240 条的话高位地址（我们那些
/// `.so` 正好都在高位）会全查不到。表放在 `.bss` 里，写满 12288 条也就 1.8 MB。
/// test16 那一轮打的是「maps 载入 4096 条映射」——正好等于旧的上限，说明表被写满了，
/// 高位那批映射（正是嫌疑最大的 HotSpot 代码缓存）根本没进表，所以 `#03` 才会连库名都没有。
const MAX_MAPS: usize = 12288;
const NAME_MAX: usize = 112;
/// 崩溃指令窗口：pc 前后各 16 条 4 字节指令，够离线 `llvm-objdump -D -b binary -m aarch64`
/// 还原「到底哪条指令取的 [null+0xc]」。
const CODE_WORDS: usize = 16;
/// maps 行最长也就是 `PATH_MAX` 那一带，256 截掉的只会是路径尾巴，字段都在行首。
const LINE_MAX: usize = 256;
/// 栈扫描的范围与条数上限：扫太深就只是在抄别人的栈。
const SCAN_BYTES: u64 = 32 * 1024;
const SCAN_HITS: u32 = 24;

/// 静态可写数据统一包一层：`UnsafeCell` 本身不是 `Sync`，而这些只在信号处理函数与安装点碰，
/// 处理函数又由 `IN_HANDLER` 串成互斥。
struct Raw<T>(UnsafeCell<T>);
unsafe impl<T> Sync for Raw<T> {}

#[derive(Clone, Copy)]
struct Map {
    start: u64,
    end: u64,
    /// 该映射在文件里的偏移；`off + (addr - start)` 就是 `addr2line` 要的那个地址。
    off: u64,
    exec: bool,
    write: bool,
    /// 原样四列 `rwxp`/`r-xp`。无名映射没有库名可报，区间和权限就是它唯一的身份。
    perms: [u8; 4],
    name_len: u8,
    name: [u8; NAME_MAX],
}

/// 一行 maps。解不出地址字段就整行丢掉，宁可少一条也不要一条错的。
fn parse_map(line: &[u8]) -> Option<Map> {
    let mut i = 0usize;
    let start = read_hex(line, &mut i)?;
    let end = if *line.get(i)? != b'-' {
        return None;
    } else {
        i += 1;
        read_hex(line, &mut i)?
    };
    i = skip_space(line, i)?;
    let perms = line.get(i..i + 4)?;
    let exec = perms[2] == b'x';
    let write = perms[1] == b'w';
    let mut p = [b'-'; 4];
    p.copy_from_slice(perms);
    i = skip_space(line, i + 4)?;
    let off = read_hex(line, &mut i)?;
    // 偏移之后还有 dev 和 inode 两列。不跳干净的话路径会读成 `00:2f 0 /vendor/lib64/...`，
    // 认库就认错了。无名映射（匿名可执行页正是本案最像的嫌疑）走完两列就到行尾，
    // 路径为空，由 `map_name` 标成「无名映射」。
    i = skip_space(line, skip_field(line, skip_field(line, i)?)?)?;
    let mut name = [0u8; NAME_MAX];
    let mut n = 0usize;
    while let Some(&b) = line.get(i) {
        if b != b'\n' && b != b'\r' && n < NAME_MAX {
            name[n] = b;
            n += 1;
        }
        i += 1;
    }
    Some(Map {
        start,
        end,
        off,
        exec,
        write,
        perms: p,
        name_len: n as u8,
        name,
    })
}

fn read_hex(line: &[u8], i: &mut usize) -> Option<u64> {
    let mut v: u64 = 0;
    let mut digits = 0usize;
    while let Some(&b) = line.get(*i) {
        let d = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => break,
        };
        v = v.wrapping_shl(4) | u64::from(d);
        *i += 1;
        digits += 1;
    }
    if digits == 0 {
        None
    } else {
        Some(v)
    }
}

fn skip_space(line: &[u8], mut i: usize) -> Option<usize> {
    while let Some(&b) = line.get(i) {
        if b == b' ' {
            i += 1;
        } else {
            break;
        }
    }
    Some(i)
}

/// 跳过一个字段：先越掉空白，再越掉非空白，返回该字段之后空白的下标（无字段时是行尾）。
fn skip_field(line: &[u8], mut i: usize) -> Option<usize> {
    i = skip_space(line, i)?;
    while let Some(&b) = line.get(i) {
        if b == b' ' {
            break;
        }
        i += 1;
    }
    Some(i)
}

/// 定长缓冲上的手写格式化：`format!` 要分配，而分配器在崩溃点上不可信。
struct Buf {
    data: [u8; 448],
    len: usize,
}

impl Buf {
    fn new() -> Buf {
        Buf {
            data: [0; 448],
            len: 0,
        }
    }
    fn txt(&mut self, s: &[u8]) -> &mut Buf {
        for &b in s {
            // 留两位：一位给下一个字符，一位给 `emit` 的 NUL。
            if self.len + 2 > self.data.len() {
                break;
            }
            self.data[self.len] = b;
            self.len += 1;
        }
        self
    }
    /// 中文提示走这个（byte 字面量不许有非 ASCII 字符），logcat 收的是 UTF-8。
    fn t(&mut self, s: &str) -> &mut Buf {
        self.txt(s.as_bytes())
    }
    fn hex(&mut self, v: u64) -> &mut Buf {
        self.txt(b"0x");
        let mut tmp = [0u8; 16];
        let mut i = 16usize;
        let mut x = v;
        loop {
            i -= 1;
            tmp[i] = b"0123456789abcdef"[(x & 0xf) as usize];
            x >>= 4;
            if x == 0 {
                break;
            }
        }
        self.txt(&tmp[i..])
    }
    fn dec(&mut self, v: u64) -> &mut Buf {
        let mut tmp = [0u8; 20];
        let mut i = 20usize;
        let mut x = v;
        loop {
            i -= 1;
            tmp[i] = b'0' + (x % 10) as u8;
            x /= 10;
            if x == 0 {
                break;
            }
        }
        self.txt(&tmp[i..])
    }
    /// 一条一行：多行条目会被 `adb logcat` 拆得看不出对应关系，libsigchain 也是一帧一条。
    unsafe fn emit(&mut self) {
        self.data[self.len] = 0;
        __android_log_write(
            LOG_ERROR,
            TAG.as_ptr() as *const c_char,
            self.data.as_ptr() as *const c_char,
        );
        self.len = 0;
    }
}

static ALT_STACK: Raw<[u8; ALT_STACK_SIZE]> = Raw(UnsafeCell::new([0; ALT_STACK_SIZE]));
static TABLE: Raw<[Map; MAX_MAPS]> = Raw(unsafe { core::mem::zeroed() });
static OLD_ACT: Raw<[libc::sigaction; NSIG]> = Raw(unsafe { core::mem::zeroed() });
static MAP_COUNT: AtomicU32 = AtomicU32::new(0);
static EVENTS: AtomicU32 = AtomicU32::new(0);
static IN_HANDLER: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

/// 装好，并把「装之前原处置是什么」作为一行文字交回调用方打进日志。
///
/// 必须在 `ensure_jvm` **之后**调：libsigchain 会截走 `sigaction`，装晚至少能确定这里的
/// `old` 是 HotSpot/ART 处理完之后的状态——`old=0(SIG_DFL)` 就是「JVM 起来了却没人接 signal 11」
/// 的直接证据，那正是 test15 推断的东西。
pub fn install() -> String {
    let mut note = String::new();
    unsafe {
        // 顺带把 test15 那个假设的现场值取出来：HotSpot 的 `set_signal_handlers()` 里有
        // `is_first_thread_in_process()` 闸门，而 app 进程的第一个线程是 Zygote fork 出来的
        // UI 线程（tid == pid）。这条命令跑在 Tauri 的工作线程上，所以 `首线程=否` 本身就是
        // 「VM 不是建在第一个线程上」的直接证据。
        let pid = libc::getpid();
        let tid = libc::gettid();
        note.push_str(&format!(
            "pid={pid} tid={tid} 首线程={} ",
            if pid == tid { "是" } else { "否" }
        ));
        let ss = libc::stack_t {
            ss_sp: ALT_STACK.0.get().cast::<c_void>(),
            ss_flags: 0,
            ss_size: ALT_STACK_SIZE,
        };
        let rc = libc::sigaltstack(&ss, core::ptr::null_mut());
        note.push_str(&format!("sigaltstack rc={rc} size={ALT_STACK_SIZE}"));
        for sig in [libc::SIGSEGV, libc::SIGBUS] {
            let mut act: libc::sigaction = core::mem::zeroed();
            // 空 sa_mask：什么都不屏蔽。屏蔽 SIGSEGV 反而会让二次崩溃卡在处理函数里出不来。
            act.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
            let f: unsafe extern "C" fn(c_int, *const libc::siginfo_t, *mut c_void) = witness;
            act.sa_sigaction = f as usize;
            let mut old: libc::sigaction = core::mem::zeroed();
            let rc = libc::sigaction(sig, &act, &mut old);
            if rc == 0 {
                (*OLD_ACT.0.get())[sig as usize] = old;
            }
            note.push_str(&format!(
                " | sig {sig} rc={rc} old={:#x}({}@{})",
                old.sa_sigaction,
                action_kind(old.sa_sigaction),
                describe_addr(old.sa_sigaction)
            ));
        }
    }
    note
}

/// 装之前那个 handler 在哪个库里。test16 只报出 `old=0x787d1d90f8(已有 handler)`，
/// 而那个地址离 libjvm 的基址只差十几 MB —— 「HotSpot 到底装没装自己的 SIGSEGV handler」
/// 是这两轮唯一的分岔口，所以装的时候（还能用 `std::fs`、还能分配）把它翻成库名。
fn describe_addr(addr: usize) -> String {
    if addr <= libc::SIG_IGN as usize {
        return "非地址".into();
    }
    let maps = match std::fs::read_to_string("/proc/self/maps") {
        Ok(text) => text,
        Err(_) => return "maps 读不到".into(),
    };
    let v = addr as u64;
    for line in maps.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.is_empty() {
            continue;
        }
        let mut range = cols[0].split('-');
        let (Some(start), Some(end)) = (range.next(), range.next()) else {
            continue;
        };
        let (Ok(s), Ok(e)) = (
            u64::from_str_radix(start, 16),
            u64::from_str_radix(end, 16),
        ) else {
            continue;
        };
        if v >= s && v < e {
            let perms = cols.get(1).copied().unwrap_or("?");
            let name = cols.get(5).copied().unwrap_or("<无名映射>");
            return format!("{name}+0x{:x} {perms}", v - s);
        }
    }
    "不在任何映射里".into()
}

fn action_kind(h: libc::sighandler_t) -> &'static str {
    if h == libc::SIG_DFL {
        "SIG_DFL"
    } else if h == libc::SIG_IGN {
        "SIG_IGN"
    } else {
        "已有 handler"
    }
}

unsafe extern "C" fn witness(sig: c_int, info: *const libc::siginfo_t, uctx: *mut c_void) {
    let reentrant = IN_HANDLER.swap(true, Ordering::AcqRel);
    let nth = EVENTS.fetch_add(1, Ordering::Relaxed);
    if !reentrant && nth < EVENTS_CAP {
        let mut b = Buf::new();
        b.t("[aurora-crash] 第 ")
            .dec(u64::from(nth) + 1)
            .t("/")
            .dec(u64::from(EVENTS_CAP))
            .t(" 次 signal ")
            .dec(sig as u64)
            .txt(sig_name(sig))
            .t(" tid=")
            .dec(libc::gettid() as u64);
        read_comm(&mut b);
        let si = if info.is_null() {
            0
        } else {
            (*info).si_addr() as u64
        };
        b.t(" si_addr=").hex(si);
        b.emit();
        if !uctx.is_null() {
            report(&mut b, uctx as *const libc::ucontext_t, si);
        } else {
            b.t("[aurora-crash] ucontext 为空，寄存器拿不到");
            b.emit();
        }
        IN_HANDLER.store(false, Ordering::Release);
    }
    chain(sig, info, uctx);
}

/// 寄存器结构按架构不同：aarch64 的 `uc_mcontext` 是 `mcontext_t`（`regs[31] / sp / pc / pstate`），
/// armv7 的是 `sigcontext`（`arm_r0..arm_r10 / arm_fp / arm_ip / arm_sp / arm_lr / arm_pc / arm_cpsr`）。
/// 两种字长读的是不同结构体的不同字段，所以只有「取寄存器」这一层分架构写，
/// 后面的 maps 还原、指令窗口、栈扫描全都共用——那部分才是这条通道的主要价值。
#[cfg(target_arch = "aarch64")]
type Mc = libc::mcontext_t;
#[cfg(target_arch = "arm")]
type Mc = libc::sigcontext;

/// pc / lr / sp / fp / 状态寄存器，按顺序返回。
#[cfg(target_arch = "aarch64")]
unsafe fn snapshot(mc: &Mc) -> (u64, u64, u64, u64, u64) {
    (
        mc.pc as u64,
        mc.regs[30] as u64,
        mc.sp as u64,
        mc.regs[29] as u64,
        mc.pstate as u64,
    )
}
#[cfg(target_arch = "arm")]
unsafe fn snapshot(mc: &Mc) -> (u64, u64, u64, u64, u64) {
    (
        mc.arm_pc as u64,
        mc.arm_lr as u64,
        mc.arm_sp as u64,
        mc.arm_fp as u64,
        mc.arm_cpsr as u64,
    )
}

/// 通用寄存器（含 fp/ip），外加它们的架构前缀，`b"x"` / `b"r"`。sp/lr/pc 已经单独成行，
/// 这里不重复——aarch64 的 `regs[29]/[30]/[31]` 就是 fp/sp/lr，与下面取到的值同源。
#[cfg(target_arch = "aarch64")]
unsafe fn gprs(mc: &Mc) -> (&'static [u8], [u64; 29]) {
    let mut out = [0u64; 29];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = mc.regs[i] as u64;
    }
    (b"x", out)
}
#[cfg(target_arch = "arm")]
unsafe fn gprs(mc: &Mc) -> (&'static [u8], [u64; 13]) {
    (
        b"r",
        [
            mc.arm_r0 as u64,
            mc.arm_r1 as u64,
            mc.arm_r2 as u64,
            mc.arm_r3 as u64,
            mc.arm_r4 as u64,
            mc.arm_r5 as u64,
            mc.arm_r6 as u64,
            mc.arm_r7 as u64,
            mc.arm_r8 as u64,
            mc.arm_r9 as u64,
            mc.arm_r10 as u64,
            mc.arm_fp as u64,
            mc.arm_ip as u64,
        ],
    )
}

/// 一个指针占几字节、帧记录要求什么对齐。ARM 的 AAPCS 帧指针是 8 字节对齐、
/// 帧记录是 `[前一个 fp, 返回地址]` 两个 4 字节字；aarch64 是 16 对齐、两个 8 字节字。
#[cfg(target_arch = "aarch64")]
const WORD: u64 = 8;
#[cfg(target_arch = "arm")]
const WORD: u64 = 4;
#[cfg(target_arch = "aarch64")]
const FP_ALIGN: u64 = 16;
#[cfg(target_arch = "arm")]
const FP_ALIGN: u64 = 8;

/// 按架构取一个字宽的指针。
#[cfg(target_arch = "aarch64")]
unsafe fn read_word(addr: u64) -> Option<u64> {
    read_u64(addr)
}
#[cfg(target_arch = "arm")]
unsafe fn read_word(addr: u64) -> Option<u64> {
    read_u32(addr)
}

unsafe fn report(b: &mut Buf, uc: *const libc::ucontext_t, si: u64) {
    let mc = &(*uc).uc_mcontext;
    let (pc, lr, sp, fp, status) = snapshot(mc);
    b.t("[aurora-crash] 寄存器 pc=")
        .hex(pc)
        .t(" lr=")
        .hex(lr)
        .t(" sp=")
        .hex(sp)
        .t(" fp=")
        .hex(fp)
        .t(" 状态=")
        .hex(status);
    b.emit();
    regs_all(b, mc);
    let (stored, parsed) = load_maps();
    if stored == 0 {
        b.t("[aurora-crash] /proc/self/maps 读不到，只剩裸地址");
        b.emit();
        return;
    }
    b.t("[aurora-crash] maps 载入 ").dec(stored as u64).t(" 条映射");
    if parsed != stored {
        // 上一轮就栽在这里：报出来的正好是上限 4096，说明高位那批映射被截掉了，
        // 而嫌疑最大的可执行匿名页恰好在最高址段。截断必须写在脸上。
        b.t("（解析出 ").dec(parsed as u64).t(" 条，超上限截掉 ").dec((parsed - stored) as u64).t(" 条）");
    }
    b.emit();
    // #0 就是出错地址本身，这一行给出「哪颗 .so + 段内偏移 + 文件偏移」。
    b.t("[aurora-crash] #0 ");
    map_line(b, pc);
    b.t("[aurora-crash] lr ");
    map_line(b, lr);
    // 出错地址本身落在哪：`null+0x1f8` 这种是解引用空对象，`未映射` 是野指针，
    // 落在某颗库的可写段则是另一类问题——这三种的修法完全不同。
    b.t("[aurora-crash] si_addr ");
    map_line(b, si);
    code_words(b, pc);
    neighbours(b, pc);
    fp_chain(b, fp);
    regs_in_code(b, mc);
    stack_scan(b, sp);
}

/// 通用寄存器原样报一遍。`si_addr=0xc` 这种「空基址 + 小偏移」要看的就一件事：
/// 哪个寄存器是 0——那条 `ldr x?, [x0, #12]`（armv7 上是 `ldr r?, [r0, #12]`）的基址寄存器
/// 总在这批里。aarch64 报 x0..x28，armv7 报 r0..r10 + fp + ip。
unsafe fn regs_all(b: &mut Buf, mc: &Mc) {
    let (prefix, regs) = gprs(mc);
    let n = regs.len();
    let mut i = 0usize;
    while i < n {
        let hi = (i + 8).min(n);
        b.t("[aurora-crash] ").txt(prefix).dec(i as u64).t("..").txt(prefix).dec((hi - 1) as u64).t(":");
        for k in i..hi {
            b.txt(b" ").hex(regs[k]);
        }
        b.emit();
        i = hi;
    }
}

/// pc 前后各 16 条指令的原始字。离线还原：
/// `llvm-objdump -D -b binary -m aarch64 --adjust-vma=<首字地址> <dump>`；
/// armv7 上多数库是 Thumb 码，得换 `-m thumb --adjust-vma=<首字地址|1>` 才对得上。
/// 只在这段窗口完整地落在同一条可执行映射里时才读，越界读就是处理函数里的二次崩溃。
unsafe fn code_words(b: &mut Buf, pc: u64) {
    let half = (CODE_WORDS as u64 / 2) * 4;
    let first = pc.saturating_sub(half) & !3;
    let last = first + (CODE_WORDS as u64) * 4;
    let ok = match lookup(pc) {
        Some(m) => m.exec && first >= m.start && last <= m.end,
        None => false,
    };
    if !ok {
        b.t("[aurora-crash] pc 附近的指令读不了（不在同一条可执行映射里），跳过反汇编窗口");
        b.emit();
        return;
    }
    b.t("[aurora-crash] 指令 @").hex(first).txt(b" =");
    let p = first as *const u32;
    for k in 0..CODE_WORDS {
        b.txt(b" ").hex(*p.add(k) as u64);
    }
    b.emit();
}

/// 出错映射左右各几条的完整 maps 行。这是分辨「无名可执行页」身份的唯一办法：
/// HotSpot 的代码缓存是一整块几十 MB 预留区里切出来的连续段，libffi 的闭包池是零散几页，
/// 邻居长什么样一眼就分开。
unsafe fn neighbours(b: &mut Buf, addr: u64) {
    let idx = match lookup_index(addr) {
        Some(i) => i,
        None => {
            b.t("[aurora-crash] 邻居跳过：地址不在表里");
            b.emit();
            return;
        }
    };
    let n = MAP_COUNT.load(Ordering::Relaxed) as usize;
    let lo = idx.saturating_sub(3);
    let hi = (idx + 4).min(n);
    b.t("[aurora-crash] pc 所在映射的邻居（`*` 是命中那条；size 按 KiB）");
    b.emit();
    let table = &*TABLE.0.get();
    for i in lo..hi {
        let m = &table[i];
        b.t("[aurora-crash]  ").txt(if i == idx { b"*" } else { b" " });
        b.hex(m.start).t("-").hex(m.end).txt(b" ").txt(&m.perms).txt(b" off=0x").hex(m.off);
        b.t(" ").dec((m.end - m.start) / 1024).t("Ki ");
        b.txt(map_name(m));
        b.emit();
    }
}

/// 地址 → 映射。只有可执行映射才报文件偏移，那才是 `addr2line` 有意义的对象。
unsafe fn map_line(b: &mut Buf, addr: u64) {
    b.hex(addr).t(" -> ");
    match lookup(addr) {
        Some(m) => {
            b.txt(map_name(m)).t(" +0x").hex(addr - m.start);
            if m.name_len == 0 {
                // 无名映射没有库名可指认，区间 / 权限 / 大小就是它全部的身份。
                b.txt(b"[").hex(m.start).t("-").hex(m.end).txt(b" ")
                    .txt(&m.perms).txt(b" ").dec((m.end - m.start) / 1024).t("Ki]");
            } else if m.exec {
                b.t("（文件偏移 0x")
                    .hex(m.off.wrapping_add(addr - m.start))
                    .t("）");
            } else if m.write {
                b.t("（可写数据段）");
            } else {
                b.t("（只读数据段）");
            }
        }
        None => {
            b.t("未映射");
        }
    }
    b.emit();
}

fn map_name(m: &'static Map) -> &'static [u8] {
    let name = &m.name[..m.name_len as usize];
    if name.is_empty() {
        "<无名映射>".as_bytes()
    } else {
        name
    }
}

/// 帧指针链。aarch64 靠 x29、armv7 靠 fp，帧记录都是 `[前一个帧指针, 返回地址]`，
/// 只差一个词宽。release 编出来的东西不一定留帧指针，走不动就停——宁可少报也不猜。
unsafe fn fp_chain(b: &mut Buf, mut fp: u64) {
    b.t("[aurora-crash] 帧指针链（没留帧指针就停在 #0）");
    b.emit();
    for k in 1..10u32 {
        if fp & (FP_ALIGN - 1) != 0 || fp < 4096 {
            return;
        }
        // 帧记录要在可读映射里而且装得下两个字；踩到别人释放掉的栈就是二次崩溃。
        match lookup(fp) {
            Some(m) if !m.exec && m.end - fp >= 2 * WORD => {}
            _ => return,
        }
        let ret = match read_word(fp + WORD) {
            Some(v) => v,
            None => return,
        };
        match lookup(ret) {
            Some(m) if m.exec => {}
            _ => return,
        }
        b.t("[aurora-crash] #").dec(u64::from(k)).t(" ");
        map_line(b, ret);
        let next = match read_word(fp) {
            Some(v) => v,
            None => return,
        };
        if next <= fp || next - fp > 0x4000 {
            return;
        }
        fp = next;
    }
}

/// 通用寄存器里凡是落在可执行映射里的值：帧链断了的时候，这是唯一还能指认调用者的寄存器证据。
unsafe fn regs_in_code(b: &mut Buf, mc: &Mc) {
    let (prefix, regs) = gprs(mc);
    let mut hits = 0u32;
    b.t("[aurora-crash] 寄存器里的代码地址（");
    b.txt(prefix).t("<n>=<段内偏移>@<库>）：");
    for (i, v) in regs.iter().enumerate() {
        let v = *v;
        if let Some(m) = lookup(v) {
            if m.exec {
                b.t(" ").txt(prefix).dec(i as u64).t("=").hex(v - m.start).t("@");
                b.txt(map_name(m));
                hits += 1;
                if hits >= 8 {
                    break;
                }
            }
        }
    }
    if hits == 0 {
        b.t(" 无");
    }
    b.emit();
}

/// 没有帧指针时唯一可用的启发式：在 sp 所在映射内扫一遍，凡是落在可执行映射里的字都报出来。
unsafe fn stack_scan(b: &mut Buf, sp: u64) {
    let m = match lookup(sp) {
        Some(m) => *m,
        None => {
            b.t("[aurora-crash] sp 不在任何映射里，跳过栈扫描");
            b.emit();
            return;
        }
    };
    let mut a = sp & !(WORD - 1);
    let stop = m.end.min(a + SCAN_BYTES);
    b.t("[aurora-crash] 栈扫描 ")
        .hex(a)
        .t("→")
        .hex(stop)
        .t("（找可执行地址，最多 ")
        .dec(u64::from(SCAN_HITS))
        .t(" 个）");
    b.emit();
    let mut hits = 0u32;
    while a + WORD <= stop && hits < SCAN_HITS {
        if let Some(v) = read_word(a) {
            let code = match lookup(v) {
                Some(m) => m.exec,
                None => false,
            };
            if code {
                b.t("[aurora-crash] sp+0x").hex(a - sp).t(" -> ");
                map_line(b, v);
                hits += 1;
            }
        }
        a += WORD;
    }
    if hits == 0 {
        b.t("[aurora-crash] 栈上没找到任何可执行地址");
        b.emit();
    }
}

/// 直接指针读。调用方已经用 `lookup` 验过范围，这里只是把「要求对齐」这件事说清楚。
#[cfg(target_arch = "aarch64")]
#[inline]
unsafe fn read_u64(addr: u64) -> Option<u64> {
    if addr & 7 != 0 {
        return None;
    }
    Some(*(addr as *const u64))
}
#[cfg(target_arch = "arm")]
#[inline]
unsafe fn read_u32(addr: u64) -> Option<u64> {
    if addr & 3 != 0 {
        return None;
    }
    Some(*(addr as *const u32) as u64)
}

/// 二分查映射。`/proc/self/maps` 本身就是按起始地址升序印的、区间互不相交，所以能二分；
/// 四千条映射配四千个栈上候选值，线性扫就是上千万次比较——在信号处理函数里不该花这个钱。
unsafe fn lookup(addr: u64) -> Option<&'static Map> {
    match lookup_index(addr) {
        Some(i) => Some(unsafe { &(*TABLE.0.get())[i] }),
        None => None,
    }
}

/// 二分查映射，返回下标（邻居条目要用）。`/proc/self/maps` 本身就是按起始地址升序印的、
/// 区间互不相交，所以能二分；四千条映射配四千个栈上候选值，线性扫就是上千万次比较——
/// 在信号处理函数里不该花这个钱。
unsafe fn lookup_index(addr: u64) -> Option<usize> {
    let table = &*TABLE.0.get();
    let mut lo = 0usize;
    let mut hi = MAP_COUNT.load(Ordering::Relaxed) as usize;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let m = &table[mid];
        if addr < m.start {
            hi = mid;
        } else if addr >= m.end {
            lo = mid + 1;
        } else {
            return Some(mid);
        }
    }
    None
}

/// 现读现解析：映射表只有在崩溃点上才是新鲜的事实（Adreno 驱动是 GL 初始化时才挂上来的）。
/// 返回「进了表的条数 / 解析成功的条数」，两者不等就是被 `MAX_MAPS` 截断，必须说出来——
/// 截断之后「未映射」这三种结论全都不可信。
unsafe fn load_maps() -> (u32, u32) {
    let fd = libc::open(MAPS_PATH.as_ptr() as *const c_char, libc::O_RDONLY);
    if fd < 0 {
        return (0, 0);
    }
    let table = &mut *TABLE.0.get();
    let mut count = 0usize;
    let mut parsed = 0usize;
    let mut chunk = [0u8; 4096];
    let mut line = [0u8; LINE_MAX];
    let mut llen = 0usize;
    loop {
        let got = libc::read(fd, chunk.as_mut_ptr().cast::<c_void>(), chunk.len());
        if got <= 0 {
            break;
        }
        let mut i = 0usize;
        while i < got as usize {
            let c = chunk[i];
            i += 1;
            if c == b'\n' {
                if llen > 0 {
                    if let Some(m) = parse_map(&line[..llen]) {
                        parsed += 1;
                        if count < MAX_MAPS {
                            table[count] = m;
                            count += 1;
                        }
                    }
                    llen = 0;
                }
                continue;
            }
            if llen < LINE_MAX {
                line[llen] = c;
                llen += 1;
            }
        }
    }
    libc::close(fd);
    MAP_COUNT.store(count as u32, Ordering::Relaxed);
    (count as u32, parsed as u32)
}

/// 不带上是哪条线程，寄存器就解释不了；`comm` 只有十几字节，读它是安全的。
unsafe fn read_comm(b: &mut Buf) {
    let mut path = [0u8; 48];
    let mut n = 0usize;
    for &c in b"/proc/self/task/" {
        path[n] = c;
        n += 1;
    }
    for &c in &dec_bytes(libc::gettid() as u64) {
        if c == 0 {
            break;
        }
        path[n] = c;
        n += 1;
    }
    for &c in b"/comm\0" {
        path[n] = c;
        n += 1;
    }
    let fd = libc::open(path.as_ptr() as *const c_char, libc::O_RDONLY);
    if fd < 0 {
        return;
    }
    let mut buf = [0u8; 32];
    let got = libc::read(fd, buf.as_mut_ptr().cast::<c_void>(), buf.len() - 1);
    libc::close(fd);
    if got <= 0 {
        return;
    }
    let mut len = got as usize;
    while len > 0 && (buf[len - 1] == b'\n' || buf[len - 1] == b'\r') {
        len -= 1;
    }
    b.t(" comm=").txt(&buf[..len]);
}

/// 把十进制写进定长数组，前补 0 到不允许的长度——省掉一处 `format!`。
fn dec_bytes(v: u64) -> [u8; 20] {
    let mut tmp = [0u8; 20];
    let mut i = 20usize;
    let mut x = v;
    loop {
        i -= 1;
        tmp[i] = b'0' + (x % 10) as u8;
        x /= 10;
        if x == 0 {
            break;
        }
    }
    let mut out = [0u8; 20];
    out[..20 - i].copy_from_slice(&tmp[i..]);
    out
}

fn sig_name(sig: c_int) -> &'static [u8] {
    match sig {
        libc::SIGSEGV => b" (SIGSEGV)",
        libc::SIGBUS => b" (SIGBUS)",
        _ => b"",
    }
}

/// 把信号交回原来的处置。这一条决定「装目击者」是不是真的不改行为。
unsafe fn chain(sig: c_int, info: *const libc::siginfo_t, uctx: *mut c_void) {
    let old = if (sig as usize) < NSIG {
        (*OLD_ACT.0.get())[sig as usize]
    } else {
        core::mem::zeroed()
    };
    let h = old.sa_sigaction;
    if h != libc::SIG_DFL && h != libc::SIG_IGN {
        let f: extern "C" fn(c_int, *const libc::siginfo_t, *mut c_void) =
            core::mem::transmute(h);
        // test16 只看到「交回去之后进程照样死」，分不清是那个 handler 认下了这发信号却没救回来，
        // 还是它压根没接管（返回了）。两条 log 夹住这一次调用，落在哪条上就是哪种。
        let mut pre = Buf::new();
        pre.t("[aurora-crash] 交回原 handler 0x")
            .hex(h as u64)
            .t("，下面这条「已返回」没出现就是它自己吞下或死在里面");
        pre.emit();
        f(sig, info, uctx);
        let mut post = Buf::new();
        post.t("[aurora-crash] 原 handler 0x")
            .hex(h as u64)
            .t(" 已返回，没有接管这发信号");
        post.emit();
        // 老 handler 返回了也不能回坏指令上，下面照样恢复默认再补一发。
    } else if h == libc::SIG_IGN {
        // 原本被忽略的信号不该送到我们手上；真到了就退出进程，别在返回后打转。
        libc::_exit(137);
    }
    let mut dfl: libc::sigaction = core::mem::zeroed();
    dfl.sa_flags = 0;
    dfl.sa_sigaction = libc::SIG_DFL;
    libc::sigaction(sig, &dfl, core::ptr::null_mut());
    let mut b = Buf::new();
    b.t("[aurora-crash] 已把 signal ")
        .dec(sig as u64)
        .t(" 恢复成默认动作，进程按原样被同一发信号终止");
    b.emit();
    libc::raise(sig);
    // test16 的现场：这一发 `raise` 没能杀死进程——Zygote 报的是 `Process 14353 exited cleanly (139)`，
    // 也就是走到了下面这个兜底。原因是 `sigaction` 被 libsigchain 截走，我们写进去的 `SIG_DFL`
    // 只记在它的链上，内核里真正的处置仍是 `art::SignalChain::Handler`，它把这一发接管后又放回去，
    // 控制流就从 `raise` 正常返回了。这一条要说清楚，否则「按原样被同一发信号终止」是句假话。
    let mut after = Buf::new();
    after
        .t("[aurora-crash] signal ")
        .dec(sig as u64)
        .t(" 补发之后进程还活着（libsigchain 接管了这一发），改走 _exit(139)");
    after.emit();
    // `raise` 之后不该还有代码可执行；真到了这里说明默认动作被别处改了，
    // 直接退出，绝不返回到那条坏指令上。
    libc::_exit(139);
}
