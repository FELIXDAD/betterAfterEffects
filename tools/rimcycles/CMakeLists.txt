# Included through entry.cmake. Keep upstream's device flags, libraries,
# RPATH and kernel install rules. No copied upstream source or SDK files.
cmake_minimum_required(VERSION 3.21)
function(rimcycles_entry)
  if(NOT TARGET cycles OR WITH_CYCLES_STANDALONE_GUI)
    message(FATAL_ERROR "Configure the standalone Cycles tree without its GUI")
  endif()
  set_property(TARGET cycles PROPERTY SOURCES "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/main.cpp")
  set_target_properties(cycles PROPERTIES OUTPUT_NAME rimcycles)
  install(FILES "${CMAKE_SOURCE_DIR}/LICENSE" DESTINATION license RENAME Cycles.txt)
endfunction()
cmake_language(DEFER CALL rimcycles_entry)
