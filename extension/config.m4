PHP_ARG_ENABLE([tracelens], [whether to enable TraceLens], [AS_HELP_STRING([--enable-tracelens], [Enable TraceLens])], [yes])
if test "$PHP_TRACELENS" != "no"; then
  PHP_NEW_EXTENSION([tracelens], [tracelens.c], [$ext_shared])
  PHP_ADD_LIBRARY_WITH_PATH([tracelens_core], [$ext_srcdir/../../target/release], [TRACELENS_SHARED_LIBADD])
  PHP_ADD_LIBRARY([pthread],, [TRACELENS_SHARED_LIBADD])
  PHP_ADD_LIBRARY([dl],, [TRACELENS_SHARED_LIBADD])
  PHP_ADD_LIBRARY([m],, [TRACELENS_SHARED_LIBADD])
  PHP_SUBST([TRACELENS_SHARED_LIBADD])
fi
