//! syscalls. every capability check happens here, in the kernel.
//!
//! deal with trap.rs: dispatch gets the trapped task's whole
//! TrapFrame and returns the TrapFrame to resume with iretq,
//! usually the same one, sometimes another task's after a context switch,
//! and blocking calls just never return to whoever called.

use alloc::collections::VecDeque;

use crate::caps::{self, Cap};
use crate::kprintln;
use crate::paging;
use crate::sched;
use crate::task::{self, TaskState};
use crate::trap::TrapFrame;

pub mod num {
    pub const YIELD: u64 = 1;
    pub const EXIT: u64 = 2;
    pub const DEBUG_WRITE: u64 = 3;
    pub const IPC_CALL: u64 = 4;
    pub const IPC_RECV: u64 = 5;
    pub const IPC_REPLY: u64 = 6;
    pub const CAP_DERIVE: u64 = 7;
    pub const TASK_SPAWN: u64 = 8;
    pub const WAIT: u64 = 9;
    pub const INPUT_READ: u64 = 10;
    pub const TICKS: u64 = 11;
    pub const SET_NAME: u64 = 12;
    pub const STATS: u64 = 13;
    pub const REBOOT: u64 = 14;
    pub const SLEEP: u64 = 15;
    pub const KILL: u64 = 16;
    pub const BLOCK_READ: u64 = 17;
    pub const BLOCK_WRITE: u64 = 18;
}

/// SYS_WAIT flags
pub const WAIT_NOHANG: u64 = 1;

pub const E_OK: u64 = 0;
pub const E_CAP_MISSING: u64 = 1;
pub const E_CAP_DENIED: u64 = 2;
pub const E_NO_REPLY_WAITING: u64 = 4;
pub const E_BAD_ARG: u64 = 5;
pub const E_NO_CHILDREN: u64 = 6;
/// the receiver handling an ipc call exited before it replied
pub const E_PEER_DIED: u64 = 7;
/// the endpoint already has a receiver working on an earlier call
pub const E_ENDPOINT_BUSY: u64 = 8;
/// nothing to do and the caller said don't wait (WAIT_NOHANG)
pub const E_WOULD_BLOCK: u64 = 9;
/// a wait (recv deadline / sleep) ran out
pub const E_TIMEDOUT: u64 = 10;

const MAX_SPAWN_ELF: usize = 2 * 1024 * 1024;
/// biggest block transfer one syscall can do (4 KiB)
const MAX_BLOCK_SECTORS: u16 = 8;

/// one ipc endpoint: synchronous handoff with one reply slot
pub struct Endpoint {
    /// callers waiting for a receiver, in order
    pub pending_callers: VecDeque<(usize, [u64; 6])>,
    /// the call this server gets to answer next
    pub active_caller: Option<usize>,
    /// the receiver that's working on `active_caller`. keeping track of this
    /// means a task exiting turns a call that would wait forever into an error.
    pub active_server: Option<usize>,
}

pub static ENDPOINTS: spin::Mutex<alloc::vec::Vec<Endpoint>> =
    spin::Mutex::new(alloc::vec::Vec::new());

pub fn create_endpoint(name: &'static str) -> u64 {
    let mut eps = ENDPOINTS.lock();
    eps.push(Endpoint {
        pending_callers: VecDeque::new(),
        active_caller: None,
        active_server: None,
    });
    let id = (eps.len() - 1) as u64;
    kprintln!("[redoubt] endpoint '{name}' = #{id}");
    id
}

/// syscall abi (int 0x80): number in rax, args in rdi,rsi,rdx,r10,r8,r9,
/// result in rax
struct Args([u64; 6]);

fn args_of(f: &TrapFrame) -> Args {
    Args([f.rdi, f.rsi, f.rdx, f.r10, f.r8, f.r9])
}

pub fn dispatch(frame_ptr: *mut TrapFrame) -> *mut TrapFrame {
    let frame = unsafe { &mut *frame_ptr };
    let tid = match sched::current() {
        Some(t) => t,
        None => {
            kprintln!("[redoubt] BUG: syscall with no current task");
            return frame_ptr;
        }
    };
    let num = frame.rax;
    let Args(a) = args_of(frame);

    match num {
        num::YIELD => yield_task(tid, frame_ptr),
        num::EXIT => exit_task(tid, a[0]),
        num::DEBUG_WRITE => {
            sys_debug_write(frame, tid, a[0], a[1], a[2]);
            frame_ptr
        }
        num::IPC_CALL => ipc_call(tid, frame_ptr, a),
        num::IPC_RECV => ipc_recv(tid, frame_ptr, a[0], a[1]),
        num::IPC_REPLY => ipc_reply(tid, frame_ptr, a),
        num::CAP_DERIVE => {
            sys_cap_derive(frame, tid, a);
            frame_ptr
        }
        num::TASK_SPAWN => {
            sys_task_spawn(frame, tid, a);
            frame_ptr
        }
        num::WAIT => sys_wait(tid, frame_ptr, a[0], a[1]),
        num::INPUT_READ => sys_input_read(tid, frame_ptr, a),
        num::TICKS => {
            frame.rax = crate::interrupts::ticks();
            frame_ptr
        }
        num::SET_NAME => {
            sys_set_name(frame, tid, a[0], a[1] as usize);
            frame_ptr
        }
        num::STATS => {
            sys_stats(frame, tid, a[0], a[1] as usize);
            frame_ptr
        }
        num::REBOOT => {
            kprintln!("[redoubt] tid {tid} requested reboot");
            crate::ata::machine_reboot()
        }
        num::SLEEP => sys_sleep(tid, frame_ptr, a[0]),
        num::KILL => sys_kill(frame_ptr, tid, a[0]),
        num::BLOCK_READ => block_io(frame_ptr, tid, a, false),
        num::BLOCK_WRITE => block_io(frame_ptr, tid, a, true),
        other => {
            kprintln!("[redoubt] tid {tid}: unknown syscall {other:#x}");
            frame.rax = u64::MAX;
            frame_ptr
        }
    }
}

/// cpu exceptions from ring 3 end up here. the trap stub gives us a normal
/// TrapFrame (throwing away the hardware error word if there is one) and it
/// goes through the same exit path as SYS_EXIT. a fault in the kernel prints
/// and halts.
#[no_mangle]
pub unsafe extern "sysv64" fn handle_user_fault(
    frame_ptr: *mut TrapFrame,
    vector: u64,
) -> *mut TrapFrame {
    let frame = &*frame_ptr;
    if frame.cs & 3 != 3 {
        kprintln!(
            "[redoubt] FATAL kernel exception #{vector} at {:#x}",
            frame.rip
        );
        loop {
            x86_64::instructions::hlt();
        }
    }

    let Some(tid) = sched::current() else {
        kprintln!("[redoubt] FATAL user exception #{vector} without current task");
        loop {
            x86_64::instructions::hlt();
        }
    };
    kprintln!(
        "[redoubt] tid {tid} faulted: exception #{vector} at {:#x}; terminating",
        frame.rip
    );
    // keep fault exits different from normal exit codes
    exit_task(tid, 0x100 + vector)
}

// ------------------------------------------------------------------ helpers

fn current_cr3() -> x86_64::PhysAddr {
    x86_64::registers::control::Cr3::read().0.start_address()
}

fn kprint_raw(s: &str) {
    crate::console::write_str(s);
}

/// read user memory through the trapping task's own page tables
fn copy_from_user(cr3: x86_64::PhysAddr, src: u64, len: usize) -> Option<alloc::vec::Vec<u8>> {
    // reject kernel addresses before walking page tables, `translate`
    // can see the shared kernel mappings too.
    if !task::user_range_valid(src, len) {
        return None;
    }
    let mut out = alloc::vec::Vec::with_capacity(len);
    for i in 0..len {
        let va = x86_64::VirtAddr::new(src + i as u64);
        let pa = paging::translate(cr3, va)?;
        let p = paging::phys_to_virt(pa).as_u64() as *const u8;
        out.push(unsafe { p.read() });
    }
    Some(out)
}

/// write kernel bytes into user memory with the same checks as
/// `copy_from_user`: the whole destination range has to be in user space
/// and be mapped before anything gets written.
fn copy_to_user(cr3: x86_64::PhysAddr, dst: u64, src: &[u8]) -> bool {
    if !task::user_range_valid(dst, src.len()) {
        return false;
    }
    for (i, b) in src.iter().enumerate() {
        let va = x86_64::VirtAddr::new(dst + i as u64);
        let Some(pa) = paging::translate(cr3, va) else {
            return false;
        };
        unsafe { (paging::phys_to_virt(pa).as_u64() as *mut u8).write(*b) };
    }
    true
}

/// SYS_DEBUG_WRITE(buf, len, raw): print bytes to the kernel console
/// output gets a "[tid N] " prefix by default, raw=1 turns off the
/// prefix for interactive stuff (the console speaking for a
/// human typing).
fn sys_debug_write(frame: &mut TrapFrame, tid: usize, buf: u64, len: u64, raw: u64) {
    let len = (len as usize).min(512);
    match copy_from_user(current_cr3(), buf, len) {
        Some(bytes) => {
            if raw == 0 {
                kprint_raw("[tid ");
                kprint_raw(&itoa_small(tid));
                kprint_raw("] ");
            }
            let text = core::str::from_utf8(&bytes).unwrap_or("<binary>\n");
            kprint_raw(text);
            if !text.ends_with('\n') && raw == 0 {
                kprint_raw("\n");
            }
            frame.rax = E_OK;
        }
        None => {
            frame.rax = E_CAP_MISSING;
        }
    }
}

fn itoa_small(mut v: usize) -> alloc::string::String {
    if v == 0 {
        return "0".into();
    }
    let mut digits = alloc::vec::Vec::new();
    while v > 0 {
        digits.push(b'0' + (v % 10) as u8);
        v /= 10;
    }
    digits.reverse();
    alloc::string::String::from_utf8(digits).unwrap()
}

// ------------------------------------------------------- yield / exit

fn yield_task(tid: usize, frame_ptr: *mut TrapFrame) -> *mut TrapFrame {
    // only queue ourselves if something else can run, otherwise keep Running
    // without touching the ready queue (pushing anyway would add a
    // duplicate on every yield).
    let next = sched::pick_next(Some(tid));
    let next = match next {
        Some(n) => n,
        None => return frame_ptr, // only task that can run: keep the cpu
    };
    task::with_tasks(|ts| {
        let t = ts
            .iter_mut()
            .find(|t| t.id == tid)
            .expect("current vanished");
        debug_assert!(t.state == TaskState::Running);
        t.saved_rsp = frame_ptr as u64;
        t.state = TaskState::Ready;
    });
    sched::make_ready(tid, false);
    unsafe { sched::resume(next) as *mut TrapFrame }
}

/// everything that happens when a task dies except handing off the cpu: becoming a
/// zombie, orphaning, giving the exit code, ipc cleanup. safe for any
/// task that's not running: it only touches the victim's saved state, never the
/// cpu. exiting yourself also hands off the cpu, see `exit_task` below.
fn terminate_lifecycle(tid: usize, code: u64) {
    // become a zombie, find our parent and any children.
    enum Fate {
        /// parent is alive and waiting: give it the code, then reap ourselves
        Deliver(usize),
        /// parent is alive but not waiting yet: stay a zombie it can read later
        Linger,
        /// no parent alive (or the kernel spawned us): nobody can wait on us
        Orphan,
    }
    // collect the orphaned zombie children while holding the task table
    // lock and queue their teardown only after letting go of it
    // (`schedule_reap` takes the same lock).
    let (fate, orphaned_zombies) = task::with_tasks(|ts| {
        let me = match ts.iter_mut().find(|t| t.id == tid) {
            Some(t) => t,
            None => return (Fate::Orphan, alloc::vec::Vec::new()),
        };
        me.state = TaskState::Zombie { code };
        let parent = me.parent;
        // orphan the children first. already dead ones get reaped right away,
        // live ones orphan themselves when they exit.
        let kids: alloc::vec::Vec<usize> = ts
            .iter()
            .filter(|t| t.parent == Some(tid))
            .map(|t| t.id)
            .collect();
        let mut orphaned_zombies = alloc::vec::Vec::new();
        for kid in kids {
            if let Some(k) = ts.iter_mut().find(|t| t.id == kid) {
                k.parent = None;
                if matches!(k.state, TaskState::Zombie { .. }) {
                    orphaned_zombies.push(kid);
                }
            }
        }
        let fate = match parent {
            Some(pid) => match ts.iter().find(|t| t.id == pid) {
                Some(p) => match p.state {
                    TaskState::BlockedWait { child } if child.is_none() || child == Some(tid) => {
                        Fate::Deliver(pid)
                    }
                    _ => Fate::Linger,
                },
                None => Fate::Orphan,
            },
            None => Fate::Orphan,
        };
        (fate, orphaned_zombies)
    });

    for zombie in orphaned_zombies {
        task::schedule_reap(zombie);
    }

    // a server can fault or exit after taking an ipc request. clean up its
    // callers before picking another task.
    abort_ipc_for_exiting_task(tid);

    match fate {
        Fate::Deliver(pid) => {
            // give the exit code to the waiting parent before anything else
            task::with_tasks(|ts| {
                let p = ts
                    .iter_mut()
                    .find(|t| t.id == pid)
                    .expect("parent vanished");
                let pf = p.saved_rsp as *mut TrapFrame;
                unsafe {
                    (*pf).rax = E_OK;
                    (*pf).rdi = tid as u64;
                    (*pf).rsi = code;
                }
                p.state = TaskState::Ready;
            });
            sched::make_ready(pid, true);
            task::schedule_reap(tid);
            kprintln!("[redoubt] tid {tid} exited (code={code:#x}) -> delivered to tid {pid}");
        }
        Fate::Linger => {
            kprintln!("[redoubt] tid {tid} exited (code={code:#x}), awaiting wait()");
        }
        Fate::Orphan => {
            task::schedule_reap(tid);
            kprintln!("[redoubt] tid {tid} exited (code={code:#x}), reaped");
        }
    }
}

/// exit for the current task: do the exit stuff, then give the cpu
/// to whoever is next. the dead task stays queued until its stack can be
/// freed safely (next trap). never returns normally: the
/// returned "frame pointer" is the next task's kernel RSP, like the trap
/// stub expects.
fn exit_task(tid: usize, code: u64) -> *mut TrapFrame {
    terminate_lifecycle(tid, code);
    sched::set_current(None);
    match sched::pick_next(None) {
        Some(next) => unsafe { sched::resume(next) as *mut TrapFrame },
        None => sched::park_idle(),
    }
}

/// take an exiting task out of all the ipc stuff. calls given to a dying
/// receiver fail on purpose, calls made by a dying task are thrown away.
fn abort_ipc_for_exiting_task(tid: usize) {
    let mut stranded = alloc::vec::Vec::new();
    {
        let mut endpoints = ENDPOINTS.lock();
        for endpoint in endpoints.iter_mut() {
            endpoint
                .pending_callers
                .retain(|(caller, _)| *caller != tid);
            if endpoint.active_caller == Some(tid) {
                endpoint.active_caller = None;
                endpoint.active_server = None;
            }
            if endpoint.active_server == Some(tid) {
                if let Some(caller) = endpoint.active_caller.take() {
                    stranded.push(caller);
                }
                endpoint.active_server = None;
            }
        }
    }

    for caller in stranded {
        let woke = task::with_tasks(|tasks| {
            let Some(task) = tasks.iter_mut().find(|task| task.id == caller) else {
                return false;
            };
            if !matches!(task.state, TaskState::BlockedCall { .. }) {
                return false;
            }
            unsafe { (*(task.saved_rsp as *mut TrapFrame)).rax = E_PEER_DIED };
            task.state = TaskState::Ready;
            true
        });
        if woke {
            sched::make_ready(caller, true);
            kprintln!("[redoubt] tid {caller}: IPC peer {tid} exited before reply");
        }
    }
}

/// sys_input_read(buf, len): take decoded keyboard bytes. if there's data
/// it gets copied into the caller's buffer and rax = count. if the queue is
/// empty the caller waits, and the keyboard interrupt fills its frame
/// (rax = count) and marks it Ready when a key comes in. with flags bit0
/// (NOHANG) it gets E_WOULD_BLOCK instead. bad args give E_BAD_ARG.
pub const INPUT_NOHANG: u64 = 1;

fn sys_input_read(tid: usize, frame_ptr: *mut TrapFrame, a: [u64; 6]) -> *mut TrapFrame {
    const MAX_READ: usize = 512;
    let buf = a[0];
    let len = (a[1] as usize).min(MAX_READ);
    let flags = a[2];
    let cr3 = task::with_tasks(|ts| ts.iter().find(|t| t.id == tid).map(|t| t.cr3));
    let Some(cr3) = cr3 else {
        let f = unsafe { &mut *frame_ptr };
        f.rax = E_BAD_ARG;
        return frame_ptr;
    };

    // wait if the queue is empty: request_read registers us as a waiter
    // and returns Parked without copying anything.
    if flags & INPUT_NOHANG != 0 {
        match crate::input::try_read(cr3, buf, len) {
            Some(n) => {
                let f = unsafe { &mut *frame_ptr };
                f.rax = n as u64;
            }
            None => {
                let f = unsafe { &mut *frame_ptr };
                f.rax = E_WOULD_BLOCK;
            }
        }
        return frame_ptr;
    }
    match crate::input::request_read(tid, cr3, buf, len) {
        crate::input::ReadOutcome::Served(n) => {
            let f = unsafe { &mut *frame_ptr };
            f.rax = n as u64;
            frame_ptr
        }
        crate::input::ReadOutcome::Parked => {
            task::with_tasks(|ts| {
                let t = ts.iter_mut().find(|t| t.id == tid).unwrap();
                t.saved_rsp = frame_ptr as u64;
                t.state = TaskState::BlockedInput;
            });
            sched::set_current(None);
            match sched::pick_next(None) {
                Some(next) => unsafe { sched::resume(next) as *mut TrapFrame },
                None => sched::park_idle(),
            }
        }
        crate::input::ReadOutcome::BadArgs => {
            let f = unsafe { &mut *frame_ptr };
            f.rax = E_BAD_ARG;
            frame_ptr
        }
    }
}

/// sys_wait(flags, child): wait until a child exits, returns (child_tid, code)
/// in rdi/rsi. child 0 means any child, otherwise only that one. with
/// WAIT_NOHANG it gives E_WOULD_BLOCK instead of waiting, and if there's no
/// matching child at all it gives E_NO_CHILDREN.
fn sys_wait(tid: usize, frame_ptr: *mut TrapFrame, flags: u64, child: u64) -> *mut TrapFrame {
    let wanted = match usize::try_from(child) {
        Ok(0) => None,
        Ok(id) => Some(id),
        Err(_) => {
            let f = unsafe { &mut *frame_ptr };
            f.rax = E_NO_CHILDREN;
            return frame_ptr;
        }
    };
    // child already exited? reap it right now
    let zombie = task::with_tasks(|ts| {
        ts.iter()
            .filter(|t| t.parent == Some(tid) && wanted.is_none_or(|id| t.id == id))
            .find(|t| matches!(t.state, TaskState::Zombie { .. }))
            .map(|t| t.id)
    });
    if let Some(zid) = zombie {
        let code = task::reap_zombie(zid).unwrap_or(0);
        let f = unsafe { &mut *frame_ptr };
        f.rax = E_OK;
        f.rdi = zid as u64;
        f.rsi = code;
        return frame_ptr;
    }

    // children still alive? wait until one exits
    let has_living = task::with_tasks(|ts| {
        ts.iter().any(|t| {
            t.parent == Some(tid)
                && wanted.is_none_or(|id| t.id == id)
                && !matches!(t.state, TaskState::Zombie { .. })
        })
    });
    if !has_living {
        let f = unsafe { &mut *frame_ptr };
        f.rax = E_NO_CHILDREN;
        return frame_ptr;
    }
    if flags & WAIT_NOHANG != 0 {
        let f = unsafe { &mut *frame_ptr };
        f.rax = E_WOULD_BLOCK;
        return frame_ptr;
    }

    task::with_tasks(|ts| {
        let t = ts.iter_mut().find(|t| t.id == tid).unwrap();
        t.saved_rsp = frame_ptr as u64;
        t.state = TaskState::BlockedWait { child: wanted };
    });
    sched::set_current(None);
    match sched::pick_next(None) {
        Some(next) => unsafe { sched::resume(next) as *mut TrapFrame },
        None => sched::park_idle(),
    }
}

// ------------------------------------------------------------------- ipc

/// check that `slot` has an Endpoint cap with `need` rights
fn get_endpoint_cap(tid: usize, slot: u64, need: u64) -> Result<u64, u64> {
    let ep = task::with_tasks(|ts| {
        let t = ts.iter_mut().find(|t| t.id == tid)?;
        match t.caps.get(slot as usize) {
            Some(Some(Cap::Endpoint { endpoint, rights })) if rights & need == need => {
                Some(*endpoint)
            }
            Some(Some(Cap::Endpoint { .. })) => None, // wrong rights, figure out which below
            Some(None) | None => None,
            _ => None,
        }
    });
    // second pass tells missing apart from denied
    let state = task::with_tasks(|ts| {
        let t = ts.iter_mut().find(|t| t.id == tid)?;
        match t.caps.get(slot as usize) {
            None | Some(None) => Some(E_CAP_MISSING),
            Some(Some(Cap::Endpoint { rights, .. })) if rights & need != need => Some(E_CAP_DENIED),
            _ => None,
        }
    });
    match (state, ep) {
        (Some(err), _) => Err(err),
        (None, Some(ep)) => Ok(ep),
        (None, None) => Err(E_CAP_DENIED),
    }
}

fn ipc_call(tid: usize, frame_ptr: *mut TrapFrame, a: [u64; 6]) -> *mut TrapFrame {
    let ep_slot = a[0];
    let msg = [a[1], a[2], a[3], a[4], a[5], 0];
    let ep_idx = match get_endpoint_cap(tid, ep_slot, caps::R_WRITE) {
        Ok(e) => e as usize,
        Err(e) => {
            let f = unsafe { &mut *frame_ptr };
            f.rax = e;
            return frame_ptr;
        }
    };

    // save the frame before maybe switching away
    task::with_tasks(|ts| {
        let t = ts.iter_mut().find(|t| t.id == tid).unwrap();
        t.saved_rsp = frame_ptr as u64;
    });

    let receiver_tid = {
        let mut eps = ENDPOINTS.lock();
        let ep = &mut eps[ep_idx];
        let mut receiver_tid = None;
        // find a receiver waiting on this endpoint
        task::with_tasks(|ts| {
            if let Some(w) = ts
                .iter_mut()
                .find(|t| matches!(t.state, TaskState::BlockedRecv { endpoint, .. } if endpoint == ep_idx as u64))
            {
                let wid = w.id;
                let wframe = w.saved_rsp as *mut TrapFrame;
                unsafe {
                    (*wframe).rax = E_OK;
                    (*wframe).rdi = tid as u64;
                    (*wframe).rsi = msg[0];
                    (*wframe).rdx = msg[1];
                    (*wframe).r10 = msg[2];
                    (*wframe).r8 = msg[3];
                    (*wframe).r9 = msg[4];
                }
                w.state = TaskState::Ready;
                sched::make_ready(wid, true);
                receiver_tid = Some(wid);
            }
        });
        if let Some(receiver) = receiver_tid {
            ep.active_caller = Some(tid);
            ep.active_server = Some(receiver);
        } else {
            ep.pending_callers.push_back((tid, msg));
        }
        receiver_tid
    };

    task::with_tasks(|ts| {
        let t = ts.iter_mut().find(|t| t.id == tid).unwrap();
        t.state = if receiver_tid.is_some() {
            TaskState::BlockedCall {
                endpoint: ep_idx as u64,
            } // waiting for reply
        } else {
            TaskState::BlockedSend {
                endpoint: ep_idx as u64,
            }
        };
    });
    sched::set_current(None);

    match sched::pick_next(None) {
        Some(next) => unsafe { sched::resume(next) as *mut TrapFrame },
        None => sched::park_idle(),
    }
}

fn ipc_recv(tid: usize, frame_ptr: *mut TrapFrame, ep_slot: u64, deadline: u64) -> *mut TrapFrame {
    let ep_idx = match get_endpoint_cap(tid, ep_slot, caps::R_READ) {
        Ok(e) => e as usize,
        Err(e) => {
            let f = unsafe { &mut *frame_ptr };
            f.rax = e;
            return frame_ptr;
        }
    };

    let delivered = {
        let mut eps = ENDPOINTS.lock();
        // this endpoint only has one reply slot. a receiver can't call recv
        // again before replying.
        if eps[ep_idx].active_caller.is_some() {
            let frame = unsafe { &mut *frame_ptr };
            frame.rax = E_ENDPOINT_BUSY;
            return frame_ptr;
        }
        match eps[ep_idx].pending_callers.pop_front() {
            Some((caller_tid, msg)) => {
                eps[ep_idx].active_caller = Some(caller_tid);
                eps[ep_idx].active_server = Some(tid);
                // the caller was waiting before a receiver showed up. it's
                // now only waiting for this receiver to reply.
                task::with_tasks(|ts| {
                    if let Some(caller) = ts.iter_mut().find(|t| t.id == caller_tid) {
                        caller.state = TaskState::BlockedCall {
                            endpoint: ep_idx as u64,
                        };
                    }
                });
                let f = unsafe { &mut *frame_ptr };
                f.rax = E_OK;
                f.rdi = caller_tid as u64;
                f.rsi = msg[0];
                f.rdx = msg[1];
                f.r10 = msg[2];
                f.r8 = msg[3];
                f.r9 = msg[4];
                true
            }
            None => false,
        }
    };
    if delivered {
        return frame_ptr;
    }

    // a deadline at or before the current tick means the caller is polling:
    // return right away instead of waiting for the next timer interrupt.
    if deadline != 0 && deadline <= crate::interrupts::ticks() {
        let frame = unsafe { &mut *frame_ptr };
        frame.rax = E_TIMEDOUT;
        return frame_ptr;
    }

    // block until someone calls (or the deadline runs out)
    task::with_tasks(|ts| {
        let t = ts.iter_mut().find(|t| t.id == tid).unwrap();
        t.saved_rsp = frame_ptr as u64;
        t.state = TaskState::BlockedRecv {
            endpoint: ep_idx as u64,
            deadline,
        };
    });
    sched::set_current(None);
    match sched::pick_next(None) {
        Some(next) => unsafe { sched::resume(next) as *mut TrapFrame },
        None => sched::park_idle(),
    }
}

fn ipc_reply(tid: usize, frame_ptr: *mut TrapFrame, a: [u64; 6]) -> *mut TrapFrame {
    let ep_slot = a[0];
    let reply = [a[1], a[2], a[3], a[4], a[5]];
    let ep_idx = match get_endpoint_cap(tid, ep_slot, caps::R_WRITE) {
        Ok(e) => e as usize,
        Err(e) => {
            let f = unsafe { &mut *frame_ptr };
            f.rax = e;
            return frame_ptr;
        }
    };

    let caller = {
        let mut endpoints = ENDPOINTS.lock();
        let endpoint = &mut endpoints[ep_idx];
        if endpoint.active_server != Some(tid) {
            None
        } else {
            endpoint.active_server = None;
            endpoint.active_caller.take()
        }
    };
    match caller {
        Some(cid) => {
            task::with_tasks(|ts| {
                let ct = ts
                    .iter_mut()
                    .find(|t| t.id == cid)
                    .expect("caller vanished");
                let cf = ct.saved_rsp as *mut TrapFrame;
                unsafe {
                    (*cf).rax = E_OK;
                    (*cf).rdi = reply[0];
                    (*cf).rsi = reply[1];
                    (*cf).rdx = reply[2];
                    (*cf).r10 = reply[3];
                    (*cf).r8 = reply[4];
                }
                ct.state = TaskState::Ready;
            });
            sched::make_ready(cid, true);
            let f = unsafe { &mut *frame_ptr };
            f.rax = E_OK;
            frame_ptr
        }
        None => {
            let f = unsafe { &mut *frame_ptr };
            f.rax = E_NO_REPLY_WAITING;
            frame_ptr
        }
    }
}

// ---------------------------------------------------------- capabilities

/// make a cap for a child's table from the caller's `src_slot`
/// spawn keeps the same kernel object (for block caps, the
/// same lba range) and only shrinks the rights mask. shrinking ranges
/// needs an explicit CAP_DERIVE in the parent's own table first.
/// same rules as sys_cap_derive, but it returns the object
/// instead of installing it.
fn derive_for_child(tid: usize, src_slot: u64, mask: u64) -> Result<Cap, u64> {
    task::with_tasks(|ts| {
        let t = ts.iter_mut().find(|t| t.id == tid).ok_or(E_CAP_MISSING)?;
        let src = match t.caps.get(src_slot as usize) {
            None | Some(None) => return Err(E_CAP_MISSING),
            Some(Some(c)) => *c,
        };
        if src.rights() & caps::R_GRANT == 0 {
            return Err(E_CAP_DENIED);
        }
        let new_rights = src.rights() & mask;
        if new_rights == 0 {
            return Err(E_CAP_DENIED);
        }
        Ok(match src {
            Cap::Endpoint { endpoint, .. } => Cap::Endpoint {
                endpoint,
                rights: new_rights,
            },
            Cap::Memory {
                base_paddr, pages, ..
            } => Cap::Memory {
                base_paddr,
                pages,
                rights: new_rights,
            },
            Cap::Block {
                disk,
                lba_start,
                lbas,
                ..
            } => Cap::Block {
                disk,
                lba_start,
                lbas,
                rights: new_rights,
            },
        })
    })
}

/// sys_task_spawn(elf_ptr, elf_len, spec_ptr, spec_words):
///
/// makes a new user task from an elf that lives in the caller's
/// address space. `spec` is an array of (src_slot, rights_mask) pairs
/// copied from the caller, each pair has to pass the grant checks and
/// becomes the child's cap at the same index. this is the only way to
/// make a process.
///
/// success -> rax=E_OK, rdi=child tid; failure -> rax=errno
fn sys_task_spawn(frame: &mut TrapFrame, tid: usize, a: [u64; 6]) {
    let elf_ptr = a[0];
    let elf_len = a[1] as usize;
    let spec_ptr = a[2];
    let spec_words = a[3] as usize;

    if elf_len == 0 || elf_len > MAX_SPAWN_ELF || spec_words % 2 != 0 {
        frame.rax = E_BAD_ARG;
        return;
    }
    if spec_words / 2 > crate::caps::CAP_TABLE_SIZE {
        frame.rax = E_BAD_ARG;
        return;
    }

    let Some(elf) = copy_from_user(current_cr3(), elf_ptr, elf_len) else {
        frame.rax = E_BAD_ARG;
        return;
    };

    // empty spec = spawn with no caps at all
    let mut child_caps: alloc::vec::Vec<Cap> = alloc::vec::Vec::new();
    if spec_words > 0 {
        let Some(spec) = copy_from_user(current_cr3(), spec_ptr, spec_words * 8) else {
            frame.rax = E_BAD_ARG;
            return;
        };
        for pair in spec.chunks_exact(16) {
            let src_slot = u64::from_le_bytes(pair[0..8].try_into().unwrap());
            let mask = u64::from_le_bytes(pair[8..16].try_into().unwrap());
            match derive_for_child(tid, src_slot, mask) {
                Ok(c) => child_caps.push(c),
                Err(e) => {
                    frame.rax = e;
                    return;
                }
            }
        }
    }

    match task::spawn_user(&elf, "user", &child_caps, Some(tid)) {
        Ok(child_tid) => {
            frame.rax = E_OK;
            frame.rdi = child_tid as u64;
        }
        Err(()) => frame.rax = E_BAD_ARG,
    }
}

/// sys_cap_derive(src_slot, mask, [r_lo, r_len]):
///   success -> rax=E_OK, rdi=new slot index
///   failure -> rax=errno
///
/// status and data are in different registers.
///
/// block caps can only shrink: the requested `[r_lo, r_lo+r_len)` has to
/// overlap the held range, the new cap covers exactly the
/// overlap. endpoint/memory caps ignore the range arguments.
fn sys_cap_derive(frame: &mut TrapFrame, tid: usize, a: [u64; 6]) {
    let src_slot = a[0];
    let mask = a[1];
    let res = task::with_tasks(|ts| {
        let t = match ts.iter_mut().find(|t| t.id == tid) {
            Some(t) => t,
            None => return Err(E_CAP_MISSING),
        };
        let src = match t.caps.get(src_slot as usize) {
            None | Some(None) => return Err(E_CAP_MISSING),
            Some(Some(c)) => *c,
        };
        if src.rights() & caps::R_GRANT == 0 {
            return Err(E_CAP_DENIED);
        }
        let new_rights = src.rights() & mask;
        if new_rights == 0 {
            return Err(E_CAP_DENIED);
        }
        // ranges only mean something for block caps;
        // only allowing zero ranges there keeps probing honest.
        if !matches!(src, Cap::Block { .. }) && (a[2] != 0 || a[3] != 0) {
            return Err(E_BAD_ARG);
        }
        let derived = match src {
            Cap::Endpoint { endpoint, .. } => Cap::Endpoint {
                endpoint,
                rights: new_rights,
            },
            Cap::Memory {
                base_paddr, pages, ..
            } => Cap::Memory {
                base_paddr,
                pages,
                rights: new_rights,
            },
            Cap::Block {
                disk,
                lba_start,
                lbas,
                ..
            } => {
                // requested range overlapped with the held range
                let req_lo = a[2];
                let req_hi = match req_lo.checked_add(a[3]) {
                    Some(h) => h,
                    None => return Err(E_BAD_ARG),
                };
                let hold_hi = lba_start.saturating_add(lbas);
                let lo = req_lo.max(lba_start);
                let hi = req_hi.min(hold_hi);
                if hi <= lo {
                    // requested range doesn't overlap the held range at all
                    return Err(E_CAP_DENIED);
                }
                Cap::Block {
                    disk,
                    lba_start: lo,
                    lbas: hi - lo,
                    rights: new_rights,
                }
            }
        };
        match t.free_cap_slot() {
            Some(slot) => {
                t.caps[slot] = Some(derived);
                Ok(slot as u64)
            }
            None => Err(E_CAP_MISSING),
        }
    });
    match res {
        Ok(slot) => {
            frame.rax = E_OK;
            frame.rdi = slot;
        }
        Err(e) => {
            frame.rax = e;
            frame.rdi = 0;
        }
    }
}

// ------------------------------------------------- stats & control

/// SYS_SET_NAME(buf, len): give this task a name (limited, cleaned up).
fn sys_set_name(frame: &mut TrapFrame, tid: usize, buf: u64, len: usize) {
    const MAX_NAME: usize = 16;
    let len = len.min(MAX_NAME);
    let Some(bytes) = copy_from_user(current_cr3(), buf, len) else {
        frame.rax = E_BAD_ARG;
        return;
    };
    let name = core::str::from_utf8(&bytes).unwrap_or("");
    task::with_tasks(|ts| {
        if let Some(t) = ts.iter_mut().find(|t| t.id == tid) {
            t.set_name(name);
        }
    });
    frame.rax = E_OK;
}

/// SYS_STATS(buf): write a fixed layout stats record
#[repr(C)]
struct SysStats {
    magic: u32,
    tick_hz: u32,
    ticks: u64,
    frames_used: u64,
    frames_total: u64,
    my_pages: u64,
    ntasks: u32,
}

fn sys_stats(frame: &mut TrapFrame, tid: usize, buf: u64, len: usize) {
    let need = core::mem::size_of::<SysStats>();
    if len < need {
        frame.rax = E_BAD_ARG;
        return;
    }
    let my_pages = task::with_tasks(|ts| {
        ts.iter()
            .find(|t| t.id == tid)
            .map(|t| t.pages)
            .unwrap_or(0)
    });
    let stats = SysStats {
        magic: 0x5244_4254, // "RDBT"
        tick_hz: 100,
        ticks: crate::interrupts::ticks(),
        frames_used: crate::frame::stats().0,
        frames_total: crate::frame::stats().1,
        my_pages,
        ntasks: task::with_tasks(|ts| ts.len() as u32),
    };
    // go through a byte buffer, no unaligned writes to user memory
    let bytes = unsafe {
        core::slice::from_raw_parts(
            (&stats as *const SysStats) as *const u8,
            core::mem::size_of::<SysStats>(),
        )
    };
    if copy_to_user(current_cr3(), buf, bytes) {
        frame.rax = E_OK;
    } else {
        frame.rax = E_BAD_ARG;
    }
}

/// SYS_SLEEP(ticks): wait until the pit ticks `ticks` times (at least 1)
fn sys_sleep(tid: usize, frame_ptr: *mut TrapFrame, delta: u64) -> *mut TrapFrame {
    if delta == 0 || delta > u32::MAX as u64 {
        let f = unsafe { &mut *frame_ptr };
        f.rax = E_BAD_ARG;
        return frame_ptr;
    }
    let until = crate::interrupts::ticks().saturating_add(delta);
    task::with_tasks(|ts| {
        let t = ts.iter_mut().find(|t| t.id == tid).unwrap();
        t.saved_rsp = frame_ptr as u64;
        t.state = TaskState::BlockedSleep { until };
    });
    sched::set_current(None);
    match sched::pick_next(None) {
        Some(next) => unsafe { sched::resume(next) as *mut TrapFrame },
        None => sched::park_idle(),
    }
}

/// SYS_KILL(tid): kill a child. only the parent can kill a task.
/// the victim goes through the normal exit path (zombie -> wait/reap),
/// including the ipc cleanup.
fn sys_kill(frame_ptr: *mut TrapFrame, tid: usize, victim: u64) -> *mut TrapFrame {
    let victim = victim as usize;
    if victim == tid {
        let f = unsafe { &mut *frame_ptr };
        f.rax = E_BAD_ARG;
        return frame_ptr;
    }
    let is_child =
        task::with_tasks(|ts| ts.iter().any(|t| t.id == victim && t.parent == Some(tid)));
    if !is_child {
        let f = unsafe { &mut *frame_ptr };
        f.rax = E_CAP_DENIED;
        return frame_ptr;
    }
    // 0x200 means supd stopped it (fault exits are 0x100 + vector). runs
    // the victim's exit right here on the killer's stack, the victim isn't
    // running. freeing the dead task's stack waits for the next trap like
    // normal.
    terminate_lifecycle(victim, 0x200);
    let f = unsafe { &mut *frame_ptr };
    f.rax = E_OK;
    frame_ptr
}

// ------------------------------------------------------------ block io

/// check that `slot` has a Cap::Block covering `[lba, lba+count)`.
/// the range is relative to the cap's own start, same as how memory caps
/// address their window.
fn check_block_cap(
    tid: usize,
    slot: u64,
    disk: u64,
    lba: u64,
    count: u64,
    need: u64,
) -> Result<(), u64> {
    let state = task::with_tasks(|ts| {
        let Some(t) = ts.iter_mut().find(|t| t.id == tid) else {
            return E_CAP_MISSING;
        };
        match t.caps.get(slot as usize) {
            None | Some(None) => E_CAP_MISSING,
            Some(Some(crate::caps::Cap::Block { .. })) => match t.caps[slot as usize] {
                Some(crate::caps::Cap::Block {
                    disk: d,
                    lba_start: _,
                    lbas,
                    rights,
                }) => {
                    let end = match lba.checked_add(count) {
                        Some(e) => e,
                        None => return E_BAD_ARG,
                    };
                    let covers = d == disk && end <= lbas;
                    if !covers {
                        E_CAP_DENIED
                    } else if rights & need != need {
                        E_CAP_DENIED
                    } else {
                        E_OK
                    }
                }
                _ => unreachable!(),
            },
            _ => E_CAP_DENIED,
        }
    });
    Ok(state).and_then(|s| if s == E_OK { Ok(()) } else { Err(s) })
}

/// SYS_BLOCK_READ/WRITE(cap_slot, rel_lba, count, buf)
fn block_io(frame_ptr: *mut TrapFrame, tid: usize, a: [u64; 6], write: bool) -> *mut TrapFrame {
    let slot = a[0];
    let rel_lba = a[1];
    let count = match u16::try_from(a[2]) {
        Ok(count) => count,
        Err(_) => {
            let f = unsafe { &mut *frame_ptr };
            f.rax = E_BAD_ARG;
            return frame_ptr;
        }
    };
    let buf = a[3];

    if count == 0 || count > MAX_BLOCK_SECTORS {
        let f = unsafe { &mut *frame_ptr };
        f.rax = E_BAD_ARG;
        return frame_ptr;
    }
    let bytes = count as usize * 512;

    // which disk does the caller mean? take it from the cap, not from the
    // arguments.
    let cap_located: Option<(u64, u64)> = task::with_tasks(|ts| {
        ts.iter()
            .find(|t| t.id == tid)
            .and_then(|t| match t.caps.get(slot as usize) {
                Some(Some(crate::caps::Cap::Block {
                    disk, lba_start, ..
                })) => Some((*disk, *lba_start)),
                _ => None,
            })
    });
    let Some((disk, cap_base)) = cap_located else {
        let f = unsafe { &mut *frame_ptr };
        f.rax = if task::with_tasks(|ts| {
            matches!(
                ts.iter()
                    .find(|t| t.id == tid)
                    .map(|t| t.caps.get(slot as usize)),
                Some(None) | None
            )
        }) {
            E_CAP_MISSING
        } else {
            E_CAP_DENIED
        };
        return frame_ptr;
    };

    let need = if write { caps::R_WRITE } else { caps::R_READ };
    if let Err(e) = check_block_cap(tid, slot, disk, rel_lba, count as u64, need) {
        let f = unsafe { &mut *frame_ptr };
        f.rax = e;
        return frame_ptr;
    }

    // turn the relative offset into a real lba inside the window
    let lba = match cap_base.checked_add(rel_lba) {
        Some(l) => l,
        None => {
            let f = unsafe { &mut *frame_ptr };
            f.rax = E_BAD_ARG;
            return frame_ptr;
        }
    };

    let cr3 = current_cr3();
    let mut sector_buf = [0u8; MAX_BLOCK_SECTORS as usize * 512];
    if write {
        if !task::user_range_valid(buf, bytes) {
            let f = unsafe { &mut *frame_ptr };
            f.rax = E_BAD_ARG;
            return frame_ptr;
        }
        let Some(data) = copy_from_user(cr3, buf, bytes) else {
            let f = unsafe { &mut *frame_ptr };
            f.rax = E_BAD_ARG;
            return frame_ptr;
        };
        sector_buf[..bytes].copy_from_slice(&data);
        match crate::block::write_sectors(disk, lba, count, &sector_buf[..bytes]) {
            Ok(()) => {
                let f = unsafe { &mut *frame_ptr };
                f.rax = E_OK;
            }
            Err(_) => {
                let f = unsafe { &mut *frame_ptr };
                f.rax = E_BAD_ARG;
            }
        }
    } else {
        match crate::block::read_sectors(disk, lba, count, &mut sector_buf[..bytes]) {
            Ok(()) => {
                if copy_to_user(cr3, buf, &sector_buf[..bytes]) {
                    let f = unsafe { &mut *frame_ptr };
                    f.rax = E_OK;
                } else {
                    let f = unsafe { &mut *frame_ptr };
                    f.rax = E_BAD_ARG;
                }
            }
            Err(_) => {
                let f = unsafe { &mut *frame_ptr };
                f.rax = E_BAD_ARG;
            }
        }
    }
    frame_ptr
}
