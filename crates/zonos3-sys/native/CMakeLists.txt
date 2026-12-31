# zonos3-capi: the C ABI wrapper (zonos3_capi.cpp) over the upstream ZONOS3-Mini
# ggml server pipeline. The upstream servers/ggml tree is added as a
# subdirectory; only the libraries of the server pipeline are built.
cmake_minimum_required(VERSION 3.24)
project(zonos3-rs-native C CXX)

# Absolute path to the upstream servers/ggml directory (contains its own
# CMakeLists with the ggml submodule, the embedded registries and the Rust
# textnorm build).
if (NOT ZONOS3_UPSTREAM)
    message(FATAL_ERROR "ZONOS3_UPSTREAM (path to servers/ggml) is required")
endif()

# build.rs links the ggml libraries statically (rustc-link-lib=static), so
# force static ggml builds: the ggml tree defaults BUILD_SHARED_LIBS to ON on
# non-MinGW Windows, which would leave the binaries requiring ggml*.dll at
# runtime. GGML_OPENMP defaults ON and would add an external OpenMP runtime
# DLL dependency (vcomp140/libomp); GGML_BACKEND_DL stays pinned OFF (also its
# default and invalid with static builds) so backends are never dynamic.
set(BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
set(GGML_BACKEND_DL OFF CACHE BOOL "" FORCE)
set(GGML_OPENMP OFF CACHE BOOL "" FORCE)
set(ZONOS3_APP OFF CACHE BOOL "" FORCE)
set(BUILD_TESTING OFF CACHE BOOL "" FORCE)
add_subdirectory(${ZONOS3_UPSTREAM} ${CMAKE_CURRENT_BINARY_DIR}/upstream)

add_library(zonos3-capi STATIC zonos3_capi.cpp zonos3_capi.h)
# The upstream CMAKE_CXX_STANDARD set inside the subdirectory does not apply
# to this target; pyhost.h needs C++17 (std::optional). MSVC also needs
# /utf-8 for the upstream sources.
target_compile_features(zonos3-capi PRIVATE cxx_std_17)
if (MSVC)
    target_compile_options(zonos3-capi PRIVATE /utf-8)
endif()
target_include_directories(zonos3-capi PUBLIC ${CMAKE_CURRENT_SOURCE_DIR})
# zonos3-server-core carries the whole pipeline (scheduler, plan_generate,
# textnorm, laci) and exports the include dirs (src, vendor, generated).
target_link_libraries(zonos3-capi PUBLIC zonos3-server-core)
