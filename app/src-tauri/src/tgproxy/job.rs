//! Job Object, в котором живёт прокси: закрылся KVT — закрылся и прокси.

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};

/// Job Object «убить при закрытии»: прокси не переживает KVT, даже аварийный выход.
pub(super) struct Job(HANDLE);

// SAFETY: handle job-объекта можно использовать из любого потока.
unsafe impl Send for Job {}

impl Job {
    pub(super) fn kill_on_close() -> std::io::Result<Self> {
        // SAFETY: без атрибутов и имени — анонимный job.
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let job = Job(handle);
        // SAFETY: структура из простых полей, нули — допустимое значение.
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: указатель и точный размер структуры нужного класса.
        let ok = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(job)
    }

    pub(super) fn assign(&self, process: HANDLE) -> std::io::Result<()> {
        // SAFETY: оба handle валидны на время вызова.
        if unsafe { AssignProcessToJobObject(self.0, process) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: handle создан в kill_on_close и закрывается один раз;
        // закрытие последнего handle завершает процессы job-объекта.
        unsafe { CloseHandle(self.0) };
    }
}
