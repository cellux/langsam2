(ns app
  (:require [test.math :as m :refer [square]]
            [test.strings :refer [shout]]))
(list (square 4) (m/cube 3) (shout "hi"))
