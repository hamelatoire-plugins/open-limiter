# Wraps the CLAP build of the plugin as an Audio Unit (AUv2) for Logic, GarageBand and other
# AU-only hosts, using clap-wrapper. The CLAP is embedded in the .component, so the AU works
# without the CLAP being installed. Run through build.sh, which passes the CLAP's path, the
# bundle name and the version.
cmake_minimum_required(VERSION 3.21)
project(open-limiter-au LANGUAGES C CXX OBJC OBJCXX)

set(PLUGIN_CLAP "" CACHE FILEPATH "The universal .clap bundle to wrap")
set(PLUGIN_NAME "" CACHE STRING "The bundle name, as bundler.toml gives it")
set(PLUGIN_VERSION "" CACHE STRING "The plugin's version")
if (NOT EXISTS "${PLUGIN_CLAP}" OR PLUGIN_NAME STREQUAL "" OR PLUGIN_VERSION STREQUAL "")
    message(FATAL_ERROR "Set PLUGIN_CLAP, PLUGIN_NAME and PLUGIN_VERSION, or run au/build.sh")
endif()

# Apple's AudioUnitSDK uses C++17 (std::byte and class template argument deduction).
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

# clap-wrapper downloads the CLAP SDK and Apple's AudioUnitSDK itself.
set(CLAP_WRAPPER_DOWNLOAD_DEPENDENCIES ON CACHE BOOL "" FORCE)

include(FetchContent)
FetchContent_Declare(clap-wrapper
    GIT_REPOSITORY https://github.com/free-audio/clap-wrapper.git
    GIT_TAG c3a2531a5e66572b4246fc64271e2103d0de37bb # v0.18.0
)
FetchContent_MakeAvailable(clap-wrapper)

add_library(limiter_auv2 MODULE)
target_add_auv2_wrapper(
    TARGET limiter_auv2
    OUTPUT_NAME "${PLUGIN_NAME}"
    BUNDLE_IDENTIFIER "com.hamelatoire.limiter"
    BUNDLE_VERSION "${PLUGIN_VERSION}"

    # An effect, so hosts put it in an audio track's insert slots. The codes identify the AU
    # in saved projects, so never change them. Apple reserves all-lowercase manufacturer codes.
    INSTRUMENT_TYPE "aufx"
    MANUFACTURER_NAME "Hamelatoire"
    MANUFACTURER_CODE "Hmlt"
    SUBTYPE_CODE "Limt"

    MACOS_EMBEDDED_CLAP_LOCATION "${PLUGIN_CLAP}"
)
