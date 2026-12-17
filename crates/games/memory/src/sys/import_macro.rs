#[macro_export]
#[allow(clippy::crate_in_macro_def)] // `crate` is the calling game crate
macro_rules! declare_game_memory {
    ($game:ident) => {
        use {
            crate::offsets,
            $crate::{
                address::Address,
                attached,
                game_version::Game,
                sys::{
                    call,
                    sys_error::{SysError, SysResult},
                },
            },
        };

        pub(crate) fn ensure_game() -> SysResult {
            match attached::game() {
                Ok(Game::$game) => Ok(()),
                _ => Err(SysError::InvalidGame {
                    expected: Game::$game,
                }),
            }
        }

        #[track_caller]
        pub fn spawn_thread_join(
            thread_start_address: impl Address,
            thread_code: Vec<u8>,
        ) -> SysResult {
            ensure_game()?;

            #[cfg(unix)]
            $crate::sys::spawn_thread_join(
                offsets::code_cave::CaveAddr::RunThreadAsm,
                thread_start_address,
                thread_code,
                offsets::module_offsets::ExternalFunctionPointer::Kernel32CreateThread,
                offsets::module_offsets::ExternalFunctionPointer::Kernel32CloseHandle,
            )?;

            #[cfg(windows)]
            $crate::sys::spawn_thread_join(thread_start_address, thread_code)?;

            Ok(())
        }

        static CALL: std::sync::Mutex<()> = std::sync::Mutex::new(());

        pub fn run_custom_function(fun: veyveytool_memory::asm::AsmFunction) -> anyhow::Result<()> {
            let _guard = CALL
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            anyhow::ensure!(
                fun.bytes.last() == Some(&0xc3)
                    && fun.bytes.len() as u64 <= $crate::sys::CUSTOM_CODE_MAX,
                "Invalid practice template"
            );
            spawn_thread_join(offsets::code_cave::CaveAddr::CustomFunction, fun.bytes)?;
            Ok(())
        }

        pub fn load_overlay(bytes: &[u8]) -> anyhow::Result<()> {
            ensure_game()?;
            let _guard = CALL
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let code = call::overlay_loader(
                offsets::module_offsets::ExternalFunctionPointer::Kernel32LoadLibraryW,
                offsets::code_cave::CaveAddr::DllPath,
                bytes,
            )?;
            spawn_thread_join(offsets::code_cave::CaveAddr::DllInjectCode, code)?;
            Ok(())
        }

        pub fn crate_game() -> Game {
            Game::$game
        }
    };
}

#[macro_export]
#[allow(clippy::crate_in_macro_def)] // `crate` is the calling game crate
macro_rules! declare_practice_calls {
    ($($abi:ident)?) => {
        pub fn run_game_function(
            function: impl Address,
            arguments: &[call::Arg],
            $($abi: call::Convention,)?
        ) -> anyhow::Result<()> {
            ensure_game()?;
            let _guard = CALL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let convention = $crate::declare_practice_calls!(@abi $($abi)?);
            let code = call::practice_call(function, arguments, convention)?;
            spawn_thread_join(offsets::code_cave::CaveAddr::CustomFunction, code)?;
            Ok(())
        }
    };
    (@abi) => { call::Convention::Cdecl };
    (@abi $abi:ident) => { $abi };
}
