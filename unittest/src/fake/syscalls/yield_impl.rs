//! Implementations of Yield system calls.

use crate::kernel_data::{with_kernel_data, KERNEL_DATA};
use crate::{ExpectedSyscall, SyscallLogEntry};

/// # Safety
/// It must be valid to write a `libtock_platform::YieldNoWaitReturn` into the
/// value pointed to by `return_ptr`. When `yield_no_wait` returns, the value
/// pointed to by `return_ptr` will be set.
pub(super) unsafe fn yield_no_wait(return_ptr: *mut libtock_platform::YieldNoWaitReturn) {
    let override_return = KERNEL_DATA.with(|refcell| {
        let mut refmut = refcell.borrow_mut();
        let kernel_data = refmut
            .as_mut()
            .expect("yield-no-wait called but no fake::Kernel exists");

        kernel_data.syscall_log.push(SyscallLogEntry::YieldNoWait);

        match kernel_data.expected_syscalls.pop_front() {
            None => None,
            Some(ExpectedSyscall::YieldNoWait { override_return }) => override_return,
            Some(expected_syscall) => expected_syscall.panic_wrong_call("yield-no-wait"),
        }
    });

    let upcall_ran = match invoke_next_upcall() {
        true => libtock_platform::YieldNoWaitReturn::Upcall,
        false => libtock_platform::YieldNoWaitReturn::NoUpcall,
    };

    if !return_ptr.is_null() {
        unsafe {
            core::ptr::write(return_ptr, override_return.unwrap_or(upcall_ran));
        }
    }
}

pub(super) fn yield_wait() {
    let skip_upcall = KERNEL_DATA.with(|refcell| {
        let mut refmut = refcell.borrow_mut();
        let kernel_data = refmut
            .as_mut()
            .expect("yield-wait called but no fake::Kernel exists");

        kernel_data.syscall_log.push(SyscallLogEntry::YieldWait);

        match kernel_data.expected_syscalls.pop_front() {
            None => false,
            Some(ExpectedSyscall::YieldWait { skip_upcall }) => skip_upcall,
            Some(expected_syscall) => expected_syscall.panic_wrong_call("yield-wait"),
        }
    });

    if skip_upcall {
        return;
    }

    // In a real Tock system, a process that calls yield-wait with no queued
    // upcalls would be put to sleep until an upcall was queued (e.g. by an
    // interrupt). However, in this single-threaded test environment, there is
    // no possibility a new upcall will be enqueued while we wait. Panicing is
    // friendlier than hanging, so we panic if there's no upcall.
    assert!(
        invoke_next_upcall(),
        "yield-wait called with no queued upcall"
    );
}

pub(super) unsafe fn yield_wait_for(
    driver_number: libtock_platform::Register,
    subscribe_number: libtock_platform::Register,
) -> [libtock_platform::Register; 3] {
    let driver_num = driver_number.try_into().expect("Too large driver ID");
    let subscribe_num = subscribe_number
        .try_into()
        .expect("Too large subscribe number");
    let args = KERNEL_DATA.with(|refcell| {
        let mut refmut = refcell.borrow_mut();
        let kernel_data = refmut
            .as_mut()
            .expect("yield-wait-for called but no fake::Kernel exists");

        kernel_data.syscall_log.push(SyscallLogEntry::YieldWaitFor {
            driver_num,
            subscribe_num,
        });

        match kernel_data.expected_syscalls.pop_front() {
            None => {}
            Some(ExpectedSyscall::YieldWaitFor { driver, subscribe }) => {
            assert_eq!(driver, driver_num, "yield-wait-for: unexpected driver number");
            assert_eq!(subscribe, subscribe_num, "yield-wait-for: unexpected subscribe number");
            }
            Some(expected_syscall) => {
                expected_syscall.panic_wrong_call("yield-wait-for")
            }
        }

        let idx = kernel_data.upcall_queue.iter()
            .position(|entry| {
                entry.id.driver_num == driver_num && entry.id.subscribe_num == subscribe_num
            })
            .expect("yield-wait-for called with no matching queued upcall (in reality, it will block forever)");

        kernel_data.upcall_queue
            .remove(idx)
            .expect("index returned by the previous function is valid")
            .args
    });

    [args.0.into(), args.1.into(), args.2.into()]
}

// Pops the next upcall off the kernel data's upcall queue and invokes it, or
// does nothing if the upcall queue was entry. The return value indicates
// whether an upcall was run. Panics if no kernel data is present.
fn invoke_next_upcall() -> bool {
    let option_queue_entry =
        with_kernel_data(|option_kernel_data| option_kernel_data.unwrap().upcall_queue.pop_front());
    match option_queue_entry {
        None => false,
        Some(queue_entry) => {
            unsafe {
                queue_entry.upcall.invoke(queue_entry.args);
            }
            true
        }
    }
}
