cmake_minimum_required(VERSION 3.14)
project(HurdlingCatsUi LANGUAGES CXX)

if(DEFINED ENV{LOGOS_MODULE_BUILDER_ROOT})
    include($ENV{LOGOS_MODULE_BUILDER_ROOT}/cmake/LogosModule.cmake)
else()
    message(FATAL_ERROR "Build it with Nix: LOGOS_MODULE_BUILDER_ROOT is not set.")
endif()

file(READ "${CMAKE_CURRENT_SOURCE_DIR}/metadata.json" METADATA_JSON)
string(JSON MODULE_NAME GET ${METADATA_JSON} name)

logos_module(
    NAME ${MODULE_NAME}
    REP_FILE src/hurdling_cats_ui.rep
    SOURCES
        src/hurdling_cats_ui_backend.h
        src/hurdling_cats_ui_backend.cpp
    INCLUDE_DIRS
        src
)
