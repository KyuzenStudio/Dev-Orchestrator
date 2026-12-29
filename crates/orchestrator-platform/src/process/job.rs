use std::{
    io,
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::Child,
    ptr::null,
};
use windows_sys::Win32::{
    Foundation::{INVALID_HANDLE_VALUE, WAIT_TIMEOUT},
    System::{Diagnostics::ToolHelp::*, JobObjects::*, Threading::*},
};

pub struct Job(OwnedHandle);

fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

impl Job {
    pub fn new() -> io::Result<Self> {
        unsafe {
            let handle = CreateJobObjectW(null(), null());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(OwnedHandle::from_raw_handle(handle));
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            check(SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ))?;
            Ok(job)
        }
    }

    pub fn assign_and_resume(&self, child: &Child, deadline: std::time::Instant) -> io::Result<()> {
        unsafe {
            check(AssignProcessToJobObject(
                self.0.as_raw_handle(),
                child.as_raw_handle(),
            ))?;
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let snapshot = OwnedHandle::from_raw_handle(snapshot);
            let mut entry = THREADENTRY32 {
                dwSize: size_of::<THREADENTRY32>() as u32,
                ..Default::default()
            };
            check(Thread32First(snapshot.as_raw_handle(), &mut entry))?;
            loop {
                if entry.th32OwnerProcessID == child.id() {
                    let thread = OpenThread(
                        THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION,
                        0,
                        entry.th32ThreadID,
                    );
                    if thread.is_null() {
                        return Err(io::Error::last_os_error());
                    }
                    let thread = OwnedHandle::from_raw_handle(thread);
                    if GetProcessIdOfThread(thread.as_raw_handle()) != child.id()
                        || WaitForSingleObject(child.as_raw_handle(), 0) != WAIT_TIMEOUT
                    {
                        return Err(io::Error::other("Suspended process is no longer available"));
                    }
                    if std::time::Instant::now() >= deadline {
                        return Err(io::Error::new(io::ErrorKind::TimedOut, "Startup timeout"));
                    }
                    if ResumeThread(thread.as_raw_handle()) != 1 {
                        return Err(io::Error::other("Could not resume the suspended service"));
                    }
                    return Ok(());
                }
                check(Thread32Next(snapshot.as_raw_handle(), &mut entry))?;
            }
        }
    }

    fn private_bytes(&self, active: u32) -> Option<usize> {
        use windows_sys::Win32::System::ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
        };
        #[repr(C)]
        struct Members {
            assigned: u32,
            count: u32,
            ids: [usize; 512],
        }
        if active > 512 {
            return None;
        }
        let mut members = Members {
            assigned: 0,
            count: 0,
            ids: [0; 512],
        };
        unsafe {
            if QueryInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectBasicProcessIdList,
                (&raw mut members).cast(),
                size_of_val(&members) as u32,
                std::ptr::null_mut(),
            ) == 0
                || members.assigned != members.count
            {
                return None;
            }
        }
        members
            .ids
            .get(..members.count as usize)?
            .iter()
            .try_fold(0usize, |total, id| {
                let mut stats = PROCESS_MEMORY_COUNTERS_EX::default();
                let mut owned = 0;
                unsafe {
                    let handle = OpenProcess(
                        PROCESS_QUERY_LIMITED_INFORMATION,
                        0,
                        u32::try_from(*id).ok()?,
                    );
                    if handle.is_null() {
                        return None;
                    }
                    let handle = OwnedHandle::from_raw_handle(handle);
                    if IsProcessInJob(handle.as_raw_handle(), self.0.as_raw_handle(), &mut owned)
                        == 0
                        || owned == 0
                        || K32GetProcessMemoryInfo(
                            handle.as_raw_handle(),
                            (&raw mut stats).cast(),
                            size_of_val(&stats) as u32,
                        ) == 0
                    {
                        return None;
                    }
                }
                total.checked_add(stats.PrivateUsage)
            })
    }

    pub fn usage(&self) -> io::Result<(u64, usize, Option<usize>)> {
        let mut cpu = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let mut memory = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        unsafe {
            check(QueryInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut cpu).cast(),
                size_of_val(&cpu) as u32,
                std::ptr::null_mut(),
            ))?;
            check(QueryInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw mut memory).cast(),
                size_of_val(&memory) as u32,
                std::ptr::null_mut(),
            ))?;
        }
        Ok((
            (cpu.TotalKernelTime + cpu.TotalUserTime) as u64,
            memory.PeakJobMemoryUsed,
            self.private_bytes(cpu.ActiveProcesses),
        ))
    }

    pub fn terminate(&self) -> io::Result<()> {
        unsafe { check(TerminateJobObject(self.0.as_raw_handle(), 1)) }
    }
}
