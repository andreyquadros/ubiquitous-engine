# Read by CMake after each project() of whisper.cpp (CMAKE_PROJECT_INCLUDE, set in takeo/.cargo/config.toml).

# ggml optimises for the machine that compiles it: a binary made on a CI runner with AVX-512 dies with an
# illegal instruction on most computers.
set(GGML_NATIVE OFF CACHE BOOL "" FORCE)

# Haswell (2013) and Zen. Keep in step with `cpu_ok` in src/host.rs, which refuses older processors.
if(CMAKE_SYSTEM_PROCESSOR MATCHES "^(x86_64|AMD64|amd64)$")
  foreach(f SSE42 AVX AVX2 FMA F16C BMI2)
    set(GGML_${f} ON CACHE BOOL "" FORCE)
  endforeach()
endif()

# With the Visual Studio generator the `cmake` crate replaces the flags of the configuration by the ones of `cc`,
# without any optimisation: transcription would be tens of times slower.
if(MSVC)
  string(APPEND CMAKE_C_FLAGS_RELEASE " /O2 /Ob2 /DNDEBUG")
  string(APPEND CMAKE_CXX_FLAGS_RELEASE " /O2 /Ob2 /DNDEBUG")
endif()
