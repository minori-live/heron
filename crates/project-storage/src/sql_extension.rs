use crate::large_object::Objects;
use crate::{Connection, Result, StorageError};
use std::ffi::CStr;
use std::path::Path;
use std::sync::{Arc, Mutex, Weak};
use turso_ext::{ContextDestructor, ResultCode, Value, ValueDestructor, ValueType};

type Operation = fn(&mut Objects, &Arc<Connection>, &[Value]) -> Result<Value>;

struct Binding {
    connection: Weak<Connection>,
    objects: Arc<Mutex<Objects>>,
    run: Operation,
}

fn argument(args: &[Value], index: usize) -> Result<i64> {
    args.get(index)
        .filter(|v| v.value_type() == ValueType::Integer)
        .and_then(Value::to_integer)
        .ok_or(StorageError::InvalidArgument)
}

fn bytes(args: &[Value], index: usize) -> Result<&[u8]> {
    args.get(index)
        .and_then(Value::blob_ref)
        .ok_or(StorageError::InvalidArgument)
}

fn register_list() -> &'static [(&'static CStr, i32, Operation)] {
    &[
        (c"lo_create", 1, |s, c, a| {
            s.create(c, argument(a, 0)?).map(Value::from_integer)
        }),
        (c"lo_open", 2, |s, c, a| {
            s.open(c, argument(a, 0)?, argument(a, 1)?)
                .map(Value::from_integer)
        }),
        (c"lo_close", 1, |s, _, a| {
            s.close(argument(a, 0)?).map(Value::from_integer)
        }),
        (c"lowrite", 2, |s, c, a| {
            s.write(c, argument(a, 0)?, bytes(a, 1)?)
                .map(Value::from_integer)
        }),
        (c"loread", 2, |s, c, a| {
            s.read(c, argument(a, 0)?, argument(a, 1)?)
                .map(Value::from_blob)
        }),
        (c"lo_lseek64", 3, |s, c, a| {
            s.seek(c, argument(a, 0)?, argument(a, 1)?, argument(a, 2)?)
                .map(Value::from_integer)
        }),
        (c"lo_tell64", 1, |s, _, a| {
            s.tell(argument(a, 0)?).map(Value::from_integer)
        }),
        (c"lo_truncate64", 2, |s, c, a| {
            s.truncate(c, argument(a, 0)?, argument(a, 1)?)
                .map(Value::from_integer)
        }),
        (c"lo_unlink", 1, |s, c, a| {
            s.unlink(c, argument(a, 0)?).map(Value::from_integer)
        }),
        (c"lo_export", 2, |s, c, a| {
            let filename = a
                .get(1)
                .and_then(Value::to_text)
                .ok_or(StorageError::InvalidArgument)?;
            if Path::new(filename).as_os_str().is_empty() {
                return Err(StorageError::InvalidArgument);
            }
            s.export(c, argument(a, 0)?, filename)
                .map(Value::from_integer)
        }),
        (c"lo_from_bytea", 2, |s, c, a| {
            let oid = s.create(c, argument(a, 0)?)?;
            let fd = s.open(c, oid, 0x20000)?;
            s.write(c, fd, bytes(a, 1)?)?;
            s.close(fd)?;
            Ok(Value::from_integer(oid))
        }),
        (c"lo_put", 3, |s, c, a| {
            let fd = s.open(c, argument(a, 0)?, 0x20000)?;
            s.seek(c, fd, argument(a, 1)?, 0)?;
            s.write(c, fd, bytes(a, 2)?)?;
            s.close(fd)?;
            Ok(Value::null())
        }),
        (c"lo_get", -1, |s, c, a| {
            let fd = s.open(c, argument(a, 0)?, 0x40000)?;
            let len = match a.len() {
                1 => {
                    let len = s.seek(c, fd, 0, 2)?;
                    s.seek(c, fd, 0, 0)?;
                    len
                }
                3 => {
                    s.seek(c, fd, argument(a, 1)?, 0)?;
                    argument(a, 2)?
                }
                _ => return Err(StorageError::InvalidArgument),
            };
            let data = s.read(c, fd, len)?;
            s.close(fd)?;
            Ok(Value::from_blob(data))
        }),
    ]
}

pub(crate) fn register(conn: &Arc<Connection>, objects: &Arc<Mutex<Objects>>) -> Result<()> {
    let mut result = Ok(());
    conn.register_static_extension(|api| {
        for &(name, argc, run) in register_list() {
            let binding = Box::into_raw(Box::new(Binding {
                connection: Arc::downgrade(conn),
                objects: Arc::clone(objects),
                run,
            })) as usize;
            // SAFETY: Turso owns this registration context during the callback. Each
            // function owns a distinct Binding, released by the registered destructor.
            let rc = unsafe {
                (api.register_scalar_function)(
                    api.ctx,
                    name.as_ptr(),
                    argc,
                    false,
                    binding,
                    invoke,
                    Some(destroy),
                    None,
                )
            };
            if !rc.is_ok() {
                // SAFETY: failed registration did not take ownership.
                unsafe { destroy(binding) };
                result = Err(StorageError::Registration);
                break;
            }
        }
    });
    result
}

unsafe extern "C" fn destroy(context: usize) {
    // SAFETY: the boxed Binding was created solely for this function registration.
    drop(unsafe { Box::from_raw(context as *mut Binding) });
}

unsafe extern "C" fn invoke(
    context: usize,
    argc: i32,
    argv: *const Value,
    _: Option<ContextDestructor>,
    _: Option<ValueDestructor>,
) -> Value {
    // SAFETY: Turso retains this exact binding during execution of a registered function.
    let binding = unsafe { &*(context as *const Binding) };
    let Some(connection) = binding.connection.upgrade() else {
        return Value::error(ResultCode::Aborted);
    };
    if connection.get_auto_commit() {
        return Value::error(ResultCode::Aborted);
    }
    let Ok(mut objects) = binding.objects.try_lock() else {
        return Value::error(ResultCode::Busy);
    };
    if objects.aborted {
        return Value::error(ResultCode::Aborted);
    }
    let args = if argc == 0 {
        &[]
    } else {
        // SAFETY: the engine passes exactly argc FFI values, valid for this call.
        unsafe { std::slice::from_raw_parts(argv, argc as usize) }
    };
    match (binding.run)(&mut objects, &connection, args) {
        Ok(value) => value,
        Err(error) => {
            objects.aborted = true;
            Value::error_with_message(error.to_string())
        }
    }
}
