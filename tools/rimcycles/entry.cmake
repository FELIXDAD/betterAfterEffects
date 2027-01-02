# Pass to CMAKE_PROJECT_INCLUDE when configuring the standalone Cycles tree.
if(PROJECT_NAME STREQUAL "Cycles" AND CMAKE_CURRENT_SOURCE_DIR STREQUAL CMAKE_SOURCE_DIR)
  include("${CMAKE_CURRENT_LIST_DIR}/CMakeLists.txt")
endif()
